use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;
use std::time::Duration;

use sqlx::{AssertSqlSafe, PgPool};
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::{PayloadDigest, RowHash};
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, RequestId, ScopeKey, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, Seq};
use sync_postgres::store::{PgStore, PgWrite};
use sync_server::access::Reader;
use sync_server::ports::store::{
    Batch, BootPosition, ReadTransaction, Replica, ReplicaRepository, Request, RequestKey,
    ResultKey, Revision, RevisionKey, RevisionRepository, RowAddress, RowRepository, RowWrite,
    ScopeHead, ScopeRepository, SerialGroup, Store, StoredResult, TextField, WriteTransaction,
};
use sync_server::revisions::{BudgetPrune, RevisionBudget, RevisionPrune};

use crate::database::{probe_registry, probe_scope, probe_tree, row_write, with_store, writable};
use crate::measured::IndexReads;

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn keyed_statements_read_only_their_keys_under_either_plan_beside_few_large_scopes_or_thousands_of_small_ones()
 {
    let mut beside_few_large = Vec::new();
    with_store("few_large_scopes", async |store, pool| {
        beside_few_large = keyed_reads_beside(&store, &pool, 4, 1000).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("thousands_of_small_scopes", async |store, pool| {
        beside_thousands_small = keyed_reads_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let only_their_keys = [
        "rows.lock of two laps, one of which every scope has: rows 2",
        "rows.find of the two: rows 2",
        "find_rows_by_ids of the two: rows 2",
        "find_children of a run's two laps: rows 2",
        "find_by_type of two cards: rows 2",
        "find_holders of a lap and a card: rows 2",
        "find_max_serials of two groups, one asked twice: row_serials 2",
        "revisions.find of two titles: text_revisions 2",
        "rows write of one renumbered lap: row_serials 3, rows 1",
        "revisions write of one put and its prune: text_revisions 4",
    ];
    let under_either_plan = ["force_custom_plan", "force_generic_plan"]
        .map(|plan| only_their_keys.map(|read| format!("{plan}: {read}")))
        .concat();
    assert_eq!(beside_few_large, under_either_plan);
    assert_eq!(beside_thousands_small, under_either_plan);
}

// One index entry of each text its account keeps, which its budget bounds, then the row and chunks of the one it removes.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_budget_reads_its_own_accounts_entries_and_no_kept_text_beside_few_large_or_thousands_small_accounts()
 {
    let mut beside_few_large = Vec::new();
    with_store("budget_few_large", async |store, pool| {
        beside_few_large = budget_prunes_beside(&store, &pool, 4, 5000).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("budget_thousands_small", async |store, pool| {
        beside_thousands_small = budget_prunes_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let own_entries_alone = [
        "force_custom_plan, 9 kept: entries text_revisions 9, rows 0, chunks nothing",
        "force_custom_plan, 499 kept: entries text_revisions 499, rows 0, chunks nothing",
        "force_custom_plan, 500 kept: entries text_revisions 501, rows 1, chunks TOAST 2",
        "force_generic_plan, 9 kept: entries text_revisions 9, rows 0, chunks nothing",
        "force_generic_plan, 499 kept: entries text_revisions 499, rows 0, chunks nothing",
        "force_generic_plan, 500 kept: entries text_revisions 501, rows 1, chunks TOAST 2",
    ];
    assert_eq!(beside_few_large, own_entries_alone);
    assert_eq!(beside_thousands_small, own_entries_alone);
}

// One index entry and one row of each version that goes, however many texts; with a prune, also the entries its budget weighs.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_forgotten_text_reads_its_own_versions_beside_few_large_or_thousands_small_accounts() {
    let mut beside_few_large = Vec::new();
    with_store("forgets_few_large", async |store, pool| {
        beside_few_large = forgets_beside(&store, &pool, 4, 5000).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("forgets_thousands_small", async |store, pool| {
        beside_thousands_small = forgets_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let own_versions_alone = [
        "force_custom_plan, one text's 300 of 500: entries text_revisions 300, rows 300",
        "force_custom_plan, one text's 300 of 500, another replaced: entries text_revisions 800, rows 300",
        "force_custom_plan, all 500 of 201 texts: entries text_revisions 500, rows 500",
        "force_generic_plan, one text's 300 of 500: entries text_revisions 300, rows 300",
        "force_generic_plan, one text's 300 of 500, another replaced: entries text_revisions 800, rows 300",
        "force_generic_plan, all 500 of 201 texts: entries text_revisions 500, rows 500",
    ];
    assert_eq!(beside_few_large, own_versions_alone);
    assert_eq!(beside_thousands_small, own_versions_alone);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_dying_tree_locks_only_its_overlays_beside_few_large_trees_or_many_small_ones() {
    let mut beside_few_large = String::new();
    with_store("governed_few_large_trees", async |store, pool| {
        beside_few_large = governed_locks_beside(&store, &pool, 4, 1000).await;
    })
    .await;

    let mut beside_thousands_small = String::new();
    with_store("governed_thousands_of_small_trees", async |store, pool| {
        beside_thousands_small = governed_locks_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let only_its_overlays = "lock_governed of a tree with two overlays, 2 locked: scopes 2";
    assert_eq!(beside_few_large, only_its_overlays);
    assert_eq!(beside_thousands_small, only_its_overlays);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_owners_overlay_rows_read_only_his_scopes_and_the_asked_type_beside_large_or_many_accounts()
 {
    let mut beside_few_large = Vec::new();
    with_store("owned_overlays_few_large", async |store, pool| {
        beside_few_large = owned_overlay_reads_beside(&store, &pool, 4, 500).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("owned_overlays_thousands_small", async |store, pool| {
        beside_thousands_small = owned_overlay_reads_beside(&store, &pool, 2000, 1).await;
    })
    .await;

    let only_his = [
        "force_custom_plan: his two trees' marks beside 20,000 cards, 4 rows: rows 4, scopes 6",
        "force_generic_plan: his two trees' marks beside 20,000 cards, 4 rows: rows 4, scopes 6",
    ];
    assert_eq!(beside_few_large, only_his);
    assert_eq!(beside_thousands_small, only_his);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_accounts_rows_read_only_his_alive_scopes_and_the_asked_types_beside_large_or_many_accounts()
 {
    let mut beside_few_large = Vec::new();
    with_store("owned_rows_few_large", async |store, pool| {
        beside_few_large = owned_rows_reads_beside(&store, &pool, 4, 500).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("owned_rows_thousands_small", async |store, pool| {
        beside_thousands_small = owned_rows_reads_beside(&store, &pool, 2000, 1).await;
    })
    .await;

    let only_his = [
        "force_custom_plan: his boards, tags and marks beside 20,000 cards and a closed tree's 1,000 tags, 8 rows: rows 8, rows_pkey scanned 5, scopes 11",
        "force_generic_plan: his boards, tags and marks beside 20,000 cards and a closed tree's 1,000 tags, 8 rows: rows 8, rows_pkey scanned 5, scopes 11",
    ];
    assert_eq!(beside_few_large, only_his);
    assert_eq!(beside_thousands_small, only_his);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_by_ref_walks_only_the_rows_naming_its_ids_beside_ten_thousand_of_their_type_and_large_or_many_scopes()
 {
    let mut beside_few_large = Vec::new();
    with_store("by_ref_few_large", async |store, pool| {
        beside_few_large = by_ref_reads_beside(&store, &pool, 4, 1000).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("by_ref_thousands_small", async |store, pool| {
        beside_thousands_small = by_ref_reads_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let opened: Vec<String> = (1..=10_000)
        .filter(|n| n % 1000 == 7 || n % 1000 == 8)
        .map(|n| format!(r#""tag{n:05}""#))
        .collect();
    let opened_in_his: Vec<String> = opened
        .iter()
        .map(|id| format!("b_ffff0001/{id}"))
        .chain([
            r#"b_ffff0002/"tag00007""#.to_string(),
            r#"b_ffff0002/"tag00008""#.to_string(),
        ])
        .collect();
    let rarely_opened_in_his: Vec<String> = (1..=10_000)
        .filter(|n| n % 1000 == 8 || n % 1000 == 9)
        .map(|n| format!(r#"b_ffff0001/"tag{n:05}""#))
        .chain([
            r#"b_ffff0002/"tag00008""#.to_string(),
            r#"b_ffff0002/"tag00009""#.to_string(),
        ])
        .collect();
    let opened = opened.join(" ");
    let opened_in_his = opened_in_his.join(" ");
    let rarely_opened_in_his = rarely_opened_in_his.join(" ");
    let in_all_his = format!("22 marks, rows 22, scopes 4004, heads 2: {rarely_opened_in_his}");
    let only_its_answer = [
        format!(
            "force_custom_plan, before analyze: boards 8 and 9 in his overlays of all his trees and 6,000 he keeps none of: {in_all_his}"
        ),
        format!(
            "force_generic_plan, before analyze: boards 8 and 9 in his overlays of all his trees and 6,000 he keeps none of: {in_all_his}"
        ),
        format!("force_custom_plan: 20 of 10,000 marks open the two boards, rows 20: {opened}"),
        format!(
            "force_custom_plan: boards 7 and 8 in his overlays of three trees: 22 marks, rows 22, scopes 4, heads 2: {opened_in_his}"
        ),
        format!("force_custom_plan: boards 8 and 9 in his overlays of all his trees: {in_all_his}"),
        format!(
            "force_custom_plan: boards 8 and 9 in his overlays of all his trees and 6,000 he keeps none of: {in_all_his}"
        ),
        format!("force_generic_plan: 20 of 10,000 marks open the two boards, rows 20: {opened}"),
        format!(
            "force_generic_plan: boards 7 and 8 in his overlays of three trees: 22 marks, rows 22, scopes 4, heads 2: {opened_in_his}"
        ),
        format!(
            "force_generic_plan: boards 8 and 9 in his overlays of all his trees: {in_all_his}"
        ),
        format!(
            "force_generic_plan: boards 8 and 9 in his overlays of all his trees and 6,000 he keeps none of: {in_all_his}"
        ),
    ];
    assert_eq!(beside_few_large, only_its_answer);
    assert_eq!(beside_thousands_small, only_its_answer);
}

// Each key and each scope it finds is one probe under either plan, before an `analyze` and after it, past two slices.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_of_some_scopes_probes_each_key_alone_beside_thousands_of_others_under_either_plan()
{
    let mut reads = Vec::new();
    with_store("rows_in_scopes_thousands", async |store, pool| {
        reads = rows_in_scopes_reads_beside(&store, &pool, 2000).await;
    })
    .await;

    assert_eq!(
        reads,
        [
            "force_custom_plan, before analyze: 6 keys, 6 rows: rows 6, rows_pkey scanned 4, scopes 9",
            "force_custom_plan, before analyze: 602 keys, 900 rows: rows 900, rows_pkey scanned 600, scopes 1201",
            "force_generic_plan, before analyze: 6 keys, 6 rows: rows 6, rows_pkey scanned 4, scopes 9",
            "force_generic_plan, before analyze: 602 keys, 900 rows: rows 900, rows_pkey scanned 600, scopes 1201",
            "force_custom_plan, after analyze: 6 keys, 6 rows: rows 6, rows_pkey scanned 4, scopes 9",
            "force_custom_plan, after analyze: 602 keys, 900 rows: rows 900, rows_pkey scanned 600, scopes 1201",
            "force_generic_plan, after analyze: 6 keys, 6 rows: rows 6, rows_pkey scanned 4, scopes 9",
            "force_generic_plan, after analyze: 602 keys, 900 rows: rows 900, rows_pkey scanned 600, scopes 1201",
        ]
    );
}

// The read probes one owner-wide entry for each id and reads no row naming none, however many overlays he keeps.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_by_ref_in_all_an_owners_overlays_walks_only_the_rows_naming_its_ids_beside_two_thousand_overlays()
 {
    let mut beside_few_large = Vec::new();
    with_store("owned_by_ref_few_large", async |store, pool| {
        beside_few_large = owned_by_ref_reads_beside(&store, &pool, 4, 1000).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("owned_by_ref_thousands_small", async |store, pool| {
        beside_thousands_small = owned_by_ref_reads_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let opened: Vec<String> = (1..=10_000)
        .filter(|n| n % 1000 == 8 || n % 1000 == 9)
        .map(|n| format!(r#"b_ffff0001/"tag{n:05}""#))
        .collect();
    let opened = opened.join(" ");
    assert_eq!(
        beside_few_large,
        [
            format!("force_custom_plan, before analyze: 20 marks, rows 20, scopes 2: {opened}"),
            format!("force_generic_plan, before analyze: 20 marks, rows 20, scopes 2: {opened}"),
            format!("force_custom_plan: 20 marks, rows 20, scopes 2: {opened}"),
            format!("force_generic_plan: 20 marks, rows 20, scopes 2: {opened}"),
        ]
    );
    assert_eq!(beside_thousands_small, beside_few_large);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn hello_boot_and_alive_reads_walk_only_the_rows_they_answer_beside_few_large_scopes_or_thousands_of_small_ones()
 {
    let mut beside_few_large = Vec::new();
    with_store("answered_few_large_scopes", async |store, pool| {
        beside_few_large = answered_reads_beside(&store, &pool, 4, 1000).await;
    })
    .await;

    let mut beside_thousands_small = Vec::new();
    with_store("answered_thousands_of_small_scopes", async |store, pool| {
        beside_thousands_small = answered_reads_beside(&store, &pool, 2000, 5).await;
    })
    .await;

    let only_their_answers = [
        "holds_visible of a board or a card, true: rows 1",
        "holds_visible of a run, false: nothing",
        "tally_visible of the cards, 20 last 1020: rows 21",
        "count_boot_rows, 21: rows 21",
        "read_boot_page, 21 rows: rows 21",
        "find_alive, 21 rows: rows 21",
    ];
    assert_eq!(beside_few_large, only_their_answers);
    assert_eq!(beside_thousands_small, only_their_answers);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_pushs_bind_and_prune_read_their_replica_alone_among_thousands_of_stored_results() {
    with_store("stored_results", async |store, pool| {
        let john = AccountId::new("John Doe").unwrap();
        let seen_at = EpochMs::new(1_000).unwrap();
        let phone = |n: u64| ReplicaId::new(&format!("rp_{n:032x}")).unwrap();
        let result = |replica: u64, n: u64| {
            let key = ResultKey::new(phone(replica), IntentNumber::new(n).unwrap());
            StoredResult::new(
                key,
                PayloadDigest::new(&Canonical::new(&Json::Null)),
                Some(Json::Null),
                0,
            )
        };

        let mut batch = Batch::new();
        for replica in 1..=2000 {
            let last_n = IntentNumber::new(2).unwrap();
            batch.put_replica(
                Replica::new(phone(replica), john.clone(), seen_at).with_last_n(last_n),
            );
            batch.put_result(result(replica, 1));
            batch.put_result(result(replica, 2));
        }
        let last_n = IntentNumber::new(2000).unwrap();
        batch.put_replica(Replica::new(phone(7), john.clone(), seen_at).with_last_n(last_n));
        for n in 3..=2000 {
            batch.put_result(result(7, n));
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
        sqlx::query("analyze").execute(&pool).await.unwrap();

        let tables = ["replicas", "results"];
        let mut write = store.maintain().await.unwrap();
        let mut reads = Vec::new();

        let before = IndexReads::new(write.connection(), "sync", &tables).await;
        let bound = write.replicas().bind(&phone(7), &john, seen_at).await.unwrap();
        let after = IndexReads::new(write.connection(), "sync", &tables).await;
        let read = after.since(&before);
        let last_n = bound.replica().last_n().get();
        reads.push(format!("bind of a replica at {last_n}: {read}"));

        let before = IndexReads::new(write.connection(), "sync", &tables).await;
        let mut batch = Batch::new();
        batch.prune_results(phone(7), IntentNumber::new(3).unwrap());
        write.results().write(&batch).await.unwrap();
        let after = IndexReads::new(write.connection(), "sync", &tables).await;
        let read = after.since(&before);
        reads.push(format!("prune of three results of 2000: {read}"));

        assert_eq!(
            reads,
            [
                "bind of a replica at 2000: replicas 2",
                "prune of three results of 2000: results 3",
            ]
        );
    })
    .await;
}

// Each account's data probe beside 2000 others' trees, replicas and requests: one index entry at most of each.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_accounts_data_probe_reads_one_entry_of_what_it_holds_beside_thousands_of_others() {
    with_store("account_data_probe", async |store, pool| {
        let seen_at = EpochMs::new(1_000).unwrap();
        let digest = PayloadDigest::new(&Canonical::new(&Json::Null));
        let phone = |n: u64| ReplicaId::new(&format!("rp_{n:032x}")).unwrap();
        let call = |account: &AccountId| {
            RequestKey::new(account.clone(), RequestId::new("Big request").unwrap())
        };

        let mut batch = Batch::new();
        for n in 1..=2000 {
            let other = AccountId::new(&format!("Other {n}")).unwrap();
            batch.put_scope(probe_tree(other.as_str(), &format!("b_{n:08x}")));
            batch.put_replica(Replica::new(phone(n), other.clone(), seen_at));
            batch.put_request(Request::new(call(&other), digest, seen_at));
        }
        let john = AccountId::new("John Doe").unwrap();
        let mary = AccountId::new("Mary Doe").unwrap();
        let mark = AccountId::new("Mark Doe").unwrap();
        let jim = AccountId::new("Jim Doe").unwrap();
        batch.put_scope(probe_tree(john.as_str(), "b_ffffffff"));
        batch.put_replica(Replica::new(phone(0xffff), mary.clone(), seen_at));
        batch.put_request(Request::new(call(&mark), digest, seen_at));
        store.maintain().await.unwrap().commit(batch).await.unwrap();
        sqlx::query("analyze").execute(&pool).await.unwrap();

        let tables = ["scopes", "replicas", "requests"];
        let mut read = store.read().await.unwrap();
        let mut reads = Vec::new();
        for (holder, account) in [
            ("a tree's", &john),
            ("a replica's", &mary),
            ("a request's", &mark),
            ("nothing's", &jim),
        ] {
            let before = IndexReads::new(read.connection(), "sync", &tables).await;
            let holds = read.find_footprint(account).await.unwrap().holds();
            let after = IndexReads::new(read.connection(), "sync", &tables).await;
            reads.push(format!(
                "{} {holder}, {holds}: {}",
                account.as_str(),
                after.since(&before)
            ));
        }

        assert_eq!(
            reads,
            [
                "John Doe a tree's, true: scopes 1",
                "Mary Doe a replica's, true: replicas 1",
                "Mark Doe a request's, true: requests 1",
                "Jim Doe nothing's, false: nothing",
            ]
        );
    })
    .await;
}

// John's 20 cards and a board among 2000 dead boards and 2000 spent cards, beside others of `each`, analyzed.
async fn answered_reads_beside(
    store: &PgStore,
    pool: &PgPool,
    others: u64,
    each: u64,
) -> Vec<String> {
    let registry = probe_registry();
    let card = registry.type_decl("card").unwrap();
    let row = |scope: &ScopeKey, row: &str| {
        let row = Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
        RowWrite::new(scope.clone(), &row)
    };
    let alive_card = |scope: &ScopeKey, n: u64, seq: u64| {
        row(
            scope,
            &format!(
                r#"{{"t": "card", "id": "card{n:05}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": {seq}, "rc": 1000, "ru": {}}}"#,
                1000 + n
            ),
        )
    };
    let dead_board = |scope: &ScopeKey, n: u64, seq: u64| {
        row(
            scope,
            &format!(
                r#"{{"t": "board", "id": "b_{n:08x}", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "seq": {seq}, "rc": 1000, "ru": 2000}}"#
            ),
        )
    };
    let spent_card = |scope: &ScopeKey, n: u64, seq: u64| {
        let id = format!("card{:05}", 50000 + n);
        let thin = format!(
            r#"{{"born":"1000:0:r_aaaaaaaaaaaa","id":"{id}","life":["dead","2000:0:r_aaaaaaaaaaaa"],"seq":{seq},"t":"card"}}"#
        );
        RowWrite::spent(
            scope.clone(),
            Arc::clone(card),
            RecordId::new(&Json::String(id.into())).unwrap(),
            Seq::new(seq).unwrap(),
            Canonical::new(&Json::parse(thin.as_bytes()).unwrap()),
        )
    };

    let john = probe_scope("John Doe").with_seq(Seq::new(4001).unwrap());
    let mut batch = Batch::new();
    for n in 1..=2000 {
        batch.put_row(dead_board(john.key(), n, 2 * n));
        batch.put_row(spent_card(john.key(), n, 2 * n + 1));
    }
    for n in 1..=20 {
        batch.put_row(alive_card(john.key(), n, 200 * n));
    }
    batch.put_row(row(
        john.key(),
        r#"{"t": "board", "id": "b_ffffffff", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "seq": 4001, "rc": 1000, "ru": 1000}"#,
    ));
    batch.put_scope(john.clone());
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let jane = probe_scope(&format!("Jane Doe {user:04}")).with_seq(Seq::new(1).unwrap());
            for n in 1..=each {
                batch.put_row(alive_card(jane.key(), n, n));
                batch.put_row(dead_board(jane.key(), n, n));
            }
            batch.put_scope(jane);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    sqlx::query("analyze").execute(pool).await.unwrap();

    let board = registry.type_decl("board").unwrap();
    let run = registry.type_decl("run").unwrap();
    let whole = BootPosition::new(Seq::new(4001).unwrap(), None).unwrap();
    let keyed_tables = ["rows", "row_serials", "text_revisions"];
    let mut read = store.read().await.unwrap();
    let mut reads = Vec::new();

    let before = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let holds = read.holds_visible(john.key(), &[board, card]).await.unwrap();
    let after = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let walked = after.since(&before);
    reads.push(format!(
        "holds_visible of a board or a card, {holds}: {walked}"
    ));

    let before = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let holds = read.holds_visible(john.key(), &[run]).await.unwrap();
    let after = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let walked = after.since(&before);
    reads.push(format!("holds_visible of a run, {holds}: {walked}"));

    let before = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let tally = read.tally_visible(john.key(), card).await.unwrap();
    let after = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let walked = after.since(&before);
    let last = tally.last_written_at().map_or(0, EpochMs::get);
    reads.push(format!(
        "tally_visible of the cards, {} last {last}: {walked}",
        tally.count()
    ));

    let before = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let boot_rows = read.count_boot_rows(john.key(), Seq::new(4001).unwrap()).await.unwrap();
    let after = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let walked = after.since(&before);
    reads.push(format!("count_boot_rows, {boot_rows}: {walked}"));

    let before = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let page = read.read_boot_page(john.key(), &whole, ByteCount::new(1_000_000)).await.unwrap();
    let after = IndexReads::new(read.connection(), "sync", &keyed_tables).await;
    let walked = after.since(&before);
    let paged = page.wire().matches(r#""seq":"#).count();
    reads.push(format!("read_boot_page, {paged} rows: {walked}"));
    drop(read);

    let mut write = store.maintain().await.unwrap();
    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let alive = write.rows().find_alive(john.key()).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let walked = after.since(&before);
    let alive = alive.read_by(Reader::new(Some(john.owner()))).len();
    reads.push(format!("find_alive, {alive} rows: {walked}"));

    reads
}

// John's two trees with two-mark overlays, one beside 20,000 cards, and his overlay of Jane's, beside `each`.
async fn owned_overlay_reads_beside(
    store: &PgStore,
    pool: &PgPool,
    others: u64,
    each: u64,
) -> Vec<String> {
    let registry = probe_registry();
    let mark = |overlay: &ScopeHead, tag: &str| {
        row_write(
            &registry,
            overlay.key(),
            &format!(
                r#"{{"t": "mark", "id": "{tag}", "f": {{"opens": ["b_00000001", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1,
                    "rc": 1000, "ru": 1000}}"#
            ),
        )
    };
    let owned = |owner: &str, tree: &str, batch: &mut Batch| {
        let tree = probe_tree(owner, tree);
        let account = AccountId::new(owner).unwrap();
        let Some(id) = tree.key().place().tree().cloned() else {
            unreachable!("a tree's key names it");
        };
        let overlay = ScopeHead::overlay(account, id);
        batch.put_row(mark(&overlay, "oak"));
        batch.put_row(mark(&overlay, "elm"));
        batch.put_scope(tree);
        batch.put_scope(overlay);
    };

    let mut batch = Batch::new();
    owned("John Doe", "b_ffff0001", &mut batch);
    owned("John Doe", "b_ffff0002", &mut batch);
    owned("Jane Doe", "b_ffff0003", &mut batch);
    let johns_of_janes = ScopeHead::overlay(
        AccountId::new("John Doe").unwrap(),
        TreeId::new("b_ffff0003").unwrap(),
    );
    batch.put_row(mark(&johns_of_janes, "ash"));
    batch.put_scope(johns_of_janes);
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let johns_first = ScopeHead::overlay(
        AccountId::new("John Doe").unwrap(),
        TreeId::new("b_ffff0001").unwrap(),
    );
    let cards: Vec<u64> = (1..=20_000).collect();
    for thousand in cards.chunks(1000) {
        let mut batch = Batch::new();
        for card in thousand {
            let card = format!(
                r#"{{"t": "card", "id": "card{card:05}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                    "born": "1000:0:r_aaaaaaaaaaaa", "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}},
                    "seq": {card}, "rc": 1000, "ru": 1000}}"#
            );
            batch.put_row(row_write(&registry, johns_first.key(), &card));
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            for tree in 1..=each {
                owned(
                    &format!("Jane Doe {user:04}"),
                    &format!("b_{user:04x}{tree:04x}"),
                    &mut batch,
                );
            }
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    sqlx::query("analyze").execute(pool).await.unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let mark_type = registry.type_id("mark").unwrap();
    let mut write = store.maintain().await.unwrap();
    let mut reads = Vec::new();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        let set_plan = format!("set local plan_cache_mode = {plan}");
        sqlx::query(AssertSqlSafe(set_plan)).execute(write.connection()).await.unwrap();

        let before = IndexReads::new(write.connection(), "sync", &["rows", "scopes"]).await;
        let found = write.rows().find_in_overlays(&john, mark_type).await.unwrap();
        let after = IndexReads::new(write.connection(), "sync", &["rows", "scopes"]).await;
        let read = after.since(&before);
        let marks = found.read_by(Reader::new(Some(&john))).len();
        reads.push(format!(
            "{plan}: his two trees' marks beside 20,000 cards, {marks} rows: {read}"
        ));
    }
    reads
}

// John's 300 trees, a closed tree's 1,000 tags and others' trees; some keys and all, with a closed and a missing one.
async fn rows_in_scopes_reads_beside(store: &PgStore, pool: &PgPool, others: u64) -> Vec<String> {
    let registry = probe_registry();
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let tag = |scope: &ScopeHead, id: &str| {
        let tag = format!(
            r#"{{"t": "tag", "id": "{id}", "life": ["alive", "{stamp}"], "born": "{stamp}",
                "f": {{"label": ["Big task", "{stamp}"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
        );
        row_write(&registry, scope.key(), &tag)
    };
    let mark = |scope: &ScopeHead, id: &str| {
        let mark = format!(
            r#"{{"t": "mark", "id": "{id}", "f": {{"opens": ["b_00000001", "{stamp}"]}}, "seq": 1, "rc": 1000,
                "ru": 1000}}"#
        );
        row_write(&registry, scope.key(), &mark)
    };
    let overlay = |owner: &str, tree: &str| {
        ScopeHead::overlay(AccountId::new(owner).unwrap(), TreeId::new(tree).unwrap())
    };

    let johns_trees: Vec<String> = (1..=300).map(|n| format!("b_ffff{n:04x}")).collect();
    let mut batch = Batch::new();
    for tree in &johns_trees {
        let tree_head = probe_tree("John Doe", tree);
        let overlay_head = overlay("John Doe", tree);
        batch.put_row(tag(&tree_head, "oak"));
        batch.put_row(tag(&tree_head, "elm"));
        batch.put_row(mark(&overlay_head, "oak"));
        batch.put_scope(tree_head);
        batch.put_scope(overlay_head);
    }
    let johns_closed = probe_tree("John Doe", "b_fffe0001").killed(EpochMs::new(5_000).unwrap());
    batch.put_scope(johns_closed.clone());
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let mut closed_tags = Batch::new();
    for n in 1..=1000 {
        closed_tags.put_row(tag(&johns_closed, &format!("tag{n:05}")));
    }
    store.maintain().await.unwrap().commit(closed_tags).await.unwrap();

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let owner = format!("Jane Doe {user:04}");
            let tree = format!("b_{user:04x}0001");
            let tree_head = probe_tree(&owner, &tree);
            let overlay_head = overlay(&owner, &tree);
            batch.put_row(tag(&tree_head, "oak"));
            batch.put_row(mark(&overlay_head, "oak"));
            batch.put_scope(tree_head);
            batch.put_scope(overlay_head);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let asked = |trees: &[String]| {
        let mut keys = vec![
            johns_closed.key().clone(),
            ScopeKey::tree(&TreeId::new("b_fffe0002").unwrap()),
        ];
        for tree in trees {
            keys.push(ScopeKey::tree(&TreeId::new(tree).unwrap()));
            keys.push(overlay("John Doe", tree).key().clone());
        }
        keys
    };
    let some = asked(&johns_trees[..2]);
    let all = asked(&johns_trees);

    let types = ["tag", "mark"].map(|name| registry.type_decl(name).unwrap().as_ref());
    let mut reads = Vec::new();
    for analyzed in ["before analyze", "after analyze"] {
        if analyzed == "after analyze" {
            sqlx::query("analyze").execute(pool).await.unwrap();
        }

        for plan in ["force_custom_plan", "force_generic_plan"] {
            for keys in [&some, &all] {
                let mut read = store.read().await.unwrap();
                let set_plan = format!("set local plan_cache_mode = {plan}");
                sqlx::query(AssertSqlSafe(set_plan)).execute(read.connection()).await.unwrap();

                let tables = ["rows", "rows_pkey", "scopes"];
                let before = IndexReads::new(read.connection(), "sync", &tables).await;
                let found = read.find_rows_in_scopes(keys, &types).await.unwrap();
                let after = IndexReads::new(read.connection(), "sync", &tables).await;

                let answered: usize = keys
                    .iter()
                    .flat_map(|key| {
                        types.iter().map(|type_decl| found.rows(key, type_decl.id()).len())
                    })
                    .sum();
                reads.push(format!(
                    "{plan}, {analyzed}: {} keys, {answered} rows: {}",
                    keys.len(),
                    after.since(&before)
                ));
            }
        }
    }
    reads
}

// John's boards, tags and marks beside his 20,000 cards, a closed tree's 1,000 tags and others' trees of `each` boards.
async fn owned_rows_reads_beside(
    store: &PgStore,
    pool: &PgPool,
    others: u64,
    each: u64,
) -> Vec<String> {
    let registry = probe_registry();
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let row = |scope: &ScopeHead, row: &str| row_write(&registry, scope.key(), row);
    let board = |scope: &ScopeHead, id: &str, life: &str| {
        row(
            scope,
            &format!(
                r#"{{"t": "board", "id": "{id}", "life": ["{life}", "{stamp}"], "born": "{stamp}", "seq": 1,
                    "rc": 1000, "ru": 1000}}"#
            ),
        )
    };
    let tag = |scope: &ScopeHead, id: &str| {
        row(
            scope,
            &format!(
                r#"{{"t": "tag", "id": "{id}", "life": ["alive", "{stamp}"], "born": "{stamp}",
                    "f": {{"label": ["Big task", "{stamp}"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
            ),
        )
    };
    let mark = |scope: &ScopeHead, id: &str| {
        row(
            scope,
            &format!(
                r#"{{"t": "mark", "id": "{id}", "f": {{"opens": ["b_00000001", "{stamp}"]}}, "seq": 1, "rc": 1000,
                    "ru": 1000}}"#
            ),
        )
    };
    let account = |name: &str| AccountId::new(name).unwrap();
    let overlay =
        |owner: &str, tree: &str| ScopeHead::overlay(account(owner), TreeId::new(tree).unwrap());
    let owned = |owner: &str, tree: &str, batch: &mut Batch| {
        let product = probe_scope(owner);
        let tree_head = probe_tree(owner, tree);
        let overlay_head = overlay(owner, tree);
        batch.put_row(board(&product, tree, "alive"));
        batch.put_row(tag(&tree_head, "oak"));
        batch.put_row(mark(&overlay_head, "oak"));
        batch.put_scope(product);
        batch.put_scope(tree_head);
        batch.put_scope(overlay_head);
    };

    let johns_scope = probe_scope("John Doe");
    let johns_first = probe_tree("John Doe", "b_ffff0001");
    let johns_second = probe_tree("John Doe", "b_ffff0002");
    let johns_closed = probe_tree("John Doe", "b_ffff0009").killed(EpochMs::new(5_000).unwrap());
    let johns_overlay = overlay("John Doe", "b_ffff0001");
    let johns_of_janes = overlay("John Doe", "b_ffff0003");
    let his_alive = [
        &johns_scope,
        &johns_first,
        &johns_second,
        &johns_overlay,
        &johns_of_janes,
    ];

    let mut batch = Batch::new();
    for scope in his_alive {
        batch.put_scope(scope.clone());
    }
    batch.put_scope(johns_closed.clone());

    batch.put_row(board(&johns_scope, "b_ffff0001", "alive"));
    batch.put_row(board(&johns_scope, "b_ffff0002", "alive"));
    batch.put_row(board(&johns_scope, "b_ffff0009", "dead"));

    batch.put_row(tag(&johns_first, "oak"));
    batch.put_row(tag(&johns_first, "elm"));
    batch.put_row(tag(&johns_second, "ash"));

    batch.put_row(mark(&johns_overlay, "oak"));
    batch.put_row(mark(&johns_of_janes, "pine"));

    owned("Jane Doe", "b_ffff0003", &mut batch);
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let cards: Vec<u64> = (1..=20_000).collect();
    for thousand in cards.chunks(1000) {
        let mut batch = Batch::new();
        for card in thousand {
            let card = format!(
                r#"{{"t": "card", "id": "card{card:05}", "life": ["alive", "{stamp}"], "born": "{stamp}",
                    "f": {{"title": ["Big task", "{stamp}"]}}, "seq": {card}, "rc": 1000, "ru": 1000}}"#
            );
            batch.put_row(row(&johns_scope, &card));
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    let mut closed_tags = Batch::new();
    for n in 1..=1000 {
        closed_tags.put_row(tag(&johns_closed, &format!("tag{n:05}")));
    }
    store.maintain().await.unwrap().commit(closed_tags).await.unwrap();

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            for tree in 1..=each {
                owned(
                    &format!("Jane Doe {user:04}"),
                    &format!("b_{user:04x}{tree:04x}"),
                    &mut batch,
                );
            }
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    sqlx::query("analyze").execute(pool).await.unwrap();

    let john = account("John Doe");
    let types = ["board", "tag", "mark"].map(|name| registry.type_decl(name).unwrap().as_ref());
    let mut read = store.read().await.unwrap();
    let mut reads = Vec::new();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        let set_plan = format!("set local plan_cache_mode = {plan}");
        sqlx::query(AssertSqlSafe(set_plan)).execute(read.connection()).await.unwrap();

        let tables = ["rows", "rows_pkey", "scopes"];
        let before = IndexReads::new(read.connection(), "sync", &tables).await;
        let found = read.find_owned_rows(&john, &types).await.unwrap();
        let after = IndexReads::new(read.connection(), "sync", &tables).await;

        let read_entries = after.since(&before);
        let answered: usize = his_alive
            .iter()
            .flat_map(|scope| {
                types.iter().map(|type_decl| found.rows(scope.key(), type_decl.id()).len())
            })
            .sum();
        reads.push(format!(
            "{plan}: his boards, tags and marks beside 20,000 cards and a closed tree's 1,000 tags, {answered} rows: \
             {read_entries}"
        ));
    }
    reads
}

// John's overlays of 10,000, 1,000 and 2,000 marks opening 1,000 boards beside others' of `each`, under either plan.
async fn by_ref_reads_beside(
    store: &PgStore,
    pool: &PgPool,
    others: u64,
    each: u64,
) -> Vec<String> {
    let registry = probe_registry();
    let mark = |overlay: &ScopeHead, n: u64| {
        row_write(
            &registry,
            overlay.key(),
            &format!(
                r#"{{"t": "mark", "id": "tag{n:05}", "f": {{"opens": ["b_{:08x}", "1000:0:r_aaaaaaaaaaaa"]}},
                    "seq": 1, "rc": 1000, "ru": 1000}}"#,
                n % 1000
            ),
        )
    };

    let johns = ScopeHead::overlay(
        AccountId::new("John Doe").unwrap(),
        TreeId::new("b_ffff0001").unwrap(),
    );
    let mut batch = Batch::new();
    batch.put_scope(probe_tree("John Doe", "b_ffff0001"));
    batch.put_scope(johns.clone());
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let marks: Vec<u64> = (1..=10_000).collect();
    for thousand in marks.chunks(1000) {
        let mut batch = Batch::new();
        for n in thousand {
            batch.put_row(mark(&johns, *n));
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let johns_second = ScopeHead::overlay(
        AccountId::new("John Doe").unwrap(),
        TreeId::new("b_ffff0002").unwrap(),
    );
    let mut batch = Batch::new();
    batch.put_scope(probe_tree("John Doe", "b_ffff0002"));
    batch.put_scope(johns_second.clone());
    for n in 1..=1000 {
        batch.put_row(mark(&johns_second, n));
    }
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let more_trees: Vec<u64> = (1..=2000).collect();
    for hundreds in more_trees.chunks(500) {
        let mut batch = Batch::new();
        for n in hundreds {
            let tree = format!("b_fffe{n:04x}");
            let overlay = ScopeHead::overlay(
                AccountId::new("John Doe").unwrap(),
                TreeId::new(&tree).unwrap(),
            );
            batch.put_row(mark(&overlay, 7));
            batch.put_scope(probe_tree("John Doe", &tree));
            batch.put_scope(overlay);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let tree = format!("b_{user:08x}");
            let overlay = ScopeHead::overlay(
                AccountId::new(&format!("Jane Doe {user:04}")).unwrap(),
                TreeId::new(&tree).unwrap(),
            );
            for n in 1..=each {
                batch.put_row(mark(&overlay, n));
            }
            batch.put_scope(probe_tree("John Doe", &tree));
            batch.put_scope(overlay);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    let opens = registry.type_decl("mark").unwrap().field("opens").unwrap();
    let boards = [7, 8].map(|n| RecordId::new(&Json::String(format!("b_{n:08x}").into())).unwrap());
    let rare_boards =
        [8, 9].map(|n| RecordId::new(&Json::String(format!("b_{n:08x}").into())).unwrap());
    let john = AccountId::new("John Doe").unwrap();
    let trees = ["b_ffff0001", "b_ffff0002", "b_00000001"].map(|tree| TreeId::new(tree).unwrap());
    let his_trees: Vec<TreeId> = ["b_ffff0001".to_string(), "b_ffff0002".to_string()]
        .into_iter()
        .chain((1..=2000).map(|n| format!("b_fffe{n:04x}")))
        .chain((1..=others).map(|user| format!("b_{user:08x}")))
        .map(|tree| TreeId::new(&tree).unwrap())
        .collect();
    let missing: Vec<TreeId> =
        (1..=6000).map(|n| TreeId::new(&format!("b_fffd{n:04x}")).unwrap()).collect();
    let his_and_missing: Vec<TreeId> = his_trees.iter().chain(&missing).cloned().collect();

    let read_in_overlays = async |write: &mut PgWrite, trees: &[TreeId], ids: &[RecordId]| {
        let before = IndexReads::new(write.connection(), "sync", &["rows", "scopes"]).await;
        let found = write.rows().find_by_ref_in_overlays(&john, trees, opens, ids).await;
        let after = IndexReads::new(write.connection(), "sync", &["rows", "scopes"]).await;
        let read = after.since(&before);

        let found = found.unwrap();
        let heads = found.heads().len();
        let marks = found.owned_by(Reader::new(Some(&john)));
        let places: Vec<String> = marks
            .iter()
            .map(|mark| {
                let tree = mark.address().scope().place().tree().cloned().unwrap();
                let id = mark.address().key().id().canonical().as_str();
                format!("{}/{id}", tree.as_str())
            })
            .collect();
        format!(
            "{} marks, {read}, heads {heads}: {}",
            marks.len(),
            places.join(" ")
        )
    };

    let mut reads = Vec::new();
    let mut stale = store.maintain().await.unwrap();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        let set_plan = format!("set local plan_cache_mode = {plan}");
        sqlx::query(AssertSqlSafe(set_plan)).execute(stale.connection()).await.unwrap();

        let read = read_in_overlays(&mut stale, &his_and_missing, &rare_boards).await;
        reads.push(format!(
            "{plan}, before analyze: boards 8 and 9 in his overlays of all his trees and 6,000 he keeps none of: {read}"
        ));
    }
    drop(stale);

    sqlx::query("analyze").execute(pool).await.unwrap();

    let mut write = store.maintain().await.unwrap();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        let set_plan = format!("set local plan_cache_mode = {plan}");
        sqlx::query(AssertSqlSafe(set_plan)).execute(write.connection()).await.unwrap();

        let before = IndexReads::new(write.connection(), "sync", &["rows"]).await;
        let found = write.rows().find_by_ref(johns.key(), opens, &boards).await.unwrap();
        let after = IndexReads::new(write.connection(), "sync", &["rows"]).await;
        let read = after.since(&before);

        let marks = found.read_by(Reader::new(Some(&john)));
        let ids: Vec<&str> =
            marks.iter().map(|mark| mark.address().key().id().canonical().as_str()).collect();
        reads.push(format!(
            "{plan}: {} of 10,000 marks open the two boards, {read}: {}",
            marks.len(),
            ids.join(" ")
        ));

        let read = read_in_overlays(&mut write, &trees, &boards).await;
        reads.push(format!(
            "{plan}: boards 7 and 8 in his overlays of three trees: {read}"
        ));

        let read = read_in_overlays(&mut write, &his_trees, &rare_boards).await;
        reads.push(format!(
            "{plan}: boards 8 and 9 in his overlays of all his trees: {read}"
        ));

        let read = read_in_overlays(&mut write, &his_and_missing, &rare_boards).await;
        reads.push(format!(
            "{plan}: boards 8 and 9 in his overlays of all his trees and 6,000 he keeps none of: {read}"
        ));
    }
    reads
}

// Jane's and Kate's overlays of John's tree beside other trees of `each` overlays, analyzed.
async fn governed_locks_beside(store: &PgStore, pool: &PgPool, others: u64, each: u64) -> String {
    let johns_tree = TreeId::new("b_ffffffff").unwrap();
    let mut batch = Batch::new();
    for reader in ["Jane Doe", "Kate Roe"] {
        let reader = AccountId::new(reader).unwrap();
        batch.put_scope(ScopeHead::overlay(reader, johns_tree.clone()));
    }
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let trees: Vec<u64> = (1..=others).collect();
    for hundred in trees.chunks(100) {
        let mut batch = Batch::new();
        for tree in hundred {
            let tree = TreeId::new(&format!("b_{tree:08x}")).unwrap();
            for reader in 1..=each {
                let reader = AccountId::new(&format!("Jane Doe {reader:04}")).unwrap();
                batch.put_scope(ScopeHead::overlay(reader, tree.clone()));
            }
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    sqlx::query("analyze").execute(pool).await.unwrap();

    let tree = writable(&probe_tree("John Doe", "b_ffffffff"));
    let mut write = store.maintain().await.unwrap();
    let before = IndexReads::new(write.connection(), "sync", &["scopes"]).await;
    let locked = write.scopes().lock_governed(slice::from_ref(&tree)).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &["scopes"]).await;
    let read = after.since(&before);
    format!(
        "lock_governed of a tree with two overlays, {} locked: {read}",
        locked.len()
    )
}

// John's 2000 laps and titles beside other scopes of `each`, their ids their own, and in every scope the same two laps.
async fn keyed_reads_beside(store: &PgStore, pool: &PgPool, others: u64, each: u64) -> Vec<String> {
    let registry = probe_registry();
    let card = registry.type_decl("card").unwrap();
    let lap = |scope: &ScopeKey, n: u64, run: &str| {
        let row = format!(
            r#"{{"t": "lap", "id": "lap{n:05}", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}},
                "v": {{"no": {n}}}, "seq": 1, "rc": 1200, "ru": 1300}}"#
        );
        let row = Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
        RowWrite::new(scope.clone(), &row)
    };
    let title = |scope: &ScopeKey, n: u64| {
        let id = RecordId::new(&Json::String(format!("card{n:05}").into())).unwrap();
        let row = RowAddress::new(scope.clone(), RecordKey::new(card.id(), id));
        TextField::new(row, card.field("title").unwrap().id())
    };
    let filled = |head: ScopeHead, first: u64, size: u64, batch: &mut Batch| {
        for n in first..first + size {
            let run = match n % 2 {
                0 => "run00001",
                _ => "run00002",
            };
            batch.put_row(lap(head.key(), n, run));
            for rev in 1..=3 {
                let key = RevisionKey::new(title(head.key(), n), Seq::new(rev).unwrap());
                let archived_at = EpochMs::new(1000 * rev).unwrap();
                batch.keep_revision(Revision::new(key, "Big task", archived_at));
            }
        }
        batch.put_row(lap(head.key(), 90001, "run90001"));
        batch.put_row(lap(head.key(), 90002, "run90001"));
        batch.put_scope(head);
    };

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let jane = probe_scope(&format!("Jane Doe {user:04}")).with_seq(Seq::new(1).unwrap());
            filled(jane, 100_000 * user, each, &mut batch);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    // His rows are stored last, so an index of every scope's rows names theirs before his.
    let john = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
    let mut batch = Batch::new();
    filled(john.clone(), 1, 2000, &mut batch);
    for card_id in ["card90001", "card90002"] {
        let row = format!(
            r#"{{"t": "card", "id": "{card_id}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
        );
        let row = Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
        batch.put_row(RowWrite::new(john.key().clone(), &row));
    }
    store.maintain().await.unwrap().commit(batch).await.unwrap();
    sqlx::query("analyze").execute(pool).await.unwrap();

    let mut reads = Vec::new();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        for table in ["sync.rows", "sync.row_serials", "sync.text_revisions"] {
            vacuum_whole(pool, table).await;
        }
        for read in keyed_reads(store, &registry, john.key(), plan).await {
            reads.push(format!("{plan}: {read}"));
        }
    }
    reads
}

// Each keyed port call in one write under a plan, with the index entries and table scans it read; none commits.
async fn keyed_reads(
    store: &PgStore,
    registry: &Registry,
    john: &ScopeKey,
    plan: &str,
) -> Vec<String> {
    let lap_type = registry.type_decl("lap").unwrap();
    let run_type = registry.type_id("run").unwrap();
    let card = registry.type_decl("card").unwrap();
    let id = |id: &str| RecordId::new(&Json::String(id.into())).unwrap();
    let lap_key = |n: &str| RecordKey::new(lap_type.id(), id(n));
    let lap_address = |n: &str| RowAddress::new(john.clone(), lap_key(n));
    let title = |n: &str| {
        let row = RowAddress::new(john.clone(), RecordKey::new(card.id(), id(n)));
        TextField::new(row, card.field("title").unwrap().id())
    };
    let lap = |n: u64, no: u64| {
        let row = format!(
            r#"{{"t": "lap", "id": "lap{n:05}", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"]}},
                "v": {{"no": {no}}}, "seq": 2, "rc": 1200, "ru": 1400}}"#
        );
        Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
    };
    let group = |run: &str| {
        let lap_no = lap_type.field("no").unwrap();
        let row = format!(
            r#"{{"t": "lap", "id": "lap00000", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}},
                "seq": 1, "rc": 1200, "ru": 1300}}"#
        );
        let row = Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
        SerialGroup::new(john.clone(), row.record(), lap_no)
    };

    let keyed_tables = ["rows", "row_serials", "text_revisions"];
    let mut write = store.maintain().await.unwrap();
    let set_plan = format!("set local plan_cache_mode = {plan}");
    sqlx::query(AssertSqlSafe(set_plan)).execute(write.connection()).await.unwrap();
    let mut reads = Vec::new();

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    write.rows().lock(&[lap_address("lap01999"), lap_address("lap90001")]).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!(
        "rows.lock of two laps, one of which every scope has: {read}"
    ));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    write.rows().find(&[lap_address("lap01999"), lap_address("lap90001")]).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("rows.find of the two: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let ids = [id("lap01999"), id("lap90001")];
    write.rows().find_rows_by_ids(john, lap_type.id(), &ids).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("find_rows_by_ids of the two: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let run = RowAddress::new(john.clone(), RecordKey::new(run_type, id("run90001")));
    write.rows().find_children(slice::from_ref(&run), lap_type.id()).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("find_children of a run's two laps: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    write.rows().find_by_type(john, card.id()).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("find_by_type of two cards: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let card_key = RecordKey::new(card.id(), id("card90001"));
    write.rows().find_holders(&[lap_key("lap01999"), card_key]).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("find_holders of a lap and a card: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let groups = [group("run00001"), group("run00002"), group("run00001")];
    write.rows().find_max_serials(&groups).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!(
        "find_max_serials of two groups, one asked twice: {read}"
    ));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let revisions = [
        RevisionKey::new(title("card01000"), Seq::new(2).unwrap()),
        RevisionKey::new(title("card01999"), Seq::new(3).unwrap()),
    ];
    write.revisions().find(&revisions).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("revisions.find of two titles: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let mut batch = Batch::new();
    batch.put_row(RowWrite::new(john.clone(), &lap(1000, 4000)));
    write.rows().write(&batch).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("rows write of one renumbered lap: {read}"));

    let before = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let mut batch = Batch::new();
    let put = RevisionKey::new(title("card01999"), Seq::new(4).unwrap());
    let archived_at = EpochMs::new(4000).unwrap();
    batch.keep_revision(Revision::new(put, "Bigger task", archived_at));
    batch.prune_revisions(RevisionPrune::Latest(BTreeMap::from([(
        title("card01999"),
        3,
    )])));
    write.revisions().write(&batch).await.unwrap();
    let after = IndexReads::new(write.connection(), "sync", &keyed_tables).await;
    let read = after.since(&before);
    reads.push(format!("revisions write of one put and its prune: {read}"));

    reads
}

// Leaves no dead index entry and every page marked visible, which one vacuum does not while a session reads an older view.
async fn vacuum_whole(pool: &PgPool, table: &str) {
    let vacuum = format!("vacuum (analyze, index_cleanup on) {table}");
    let unmarked = "select relpages - relallvisible from pg_class where oid = $1::text::regclass";

    for _ in 0..100 {
        sqlx::query(AssertSqlSafe(vacuum.clone())).execute(pool).await.unwrap();
        let pages: i32 = sqlx::query_scalar(unmarked).bind(table).fetch_one(pool).await.unwrap();
        if pages == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("a hundred vacuums left pages of {table} unmarked: another session holds an older view");
}

// One text replaced in accounts of 9, 499 and 500 long kept ones beside others of `each`, vacuumed before each; none commits.
async fn budget_prunes_beside(
    store: &PgStore,
    pool: &PgPool,
    others: u64,
    each: u64,
) -> Vec<String> {
    let card = store.registry().type_decl("card").unwrap();
    let title = |scope: &ScopeKey, n: u64| {
        let id = RecordId::new(&Json::String(format!("card{n:05}").into())).unwrap();
        let row = RowAddress::new(scope.clone(), RecordKey::new(card.id(), id));
        TextField::new(row, card.field("title").unwrap().id())
    };
    let kept = |scope: &ScopeKey, n: u64, text: &str| {
        let key = RevisionKey::new(title(scope, n), Seq::new(n).unwrap());
        Revision::new(key, text, EpochMs::new(1000 + n).unwrap())
    };
    let long_text = |n: u64| {
        let hashes = (0..60).map(|part| RowHash::sha256(format!("{n} {part}").as_bytes()));
        hashes.map(|hash| hash.to_string()).collect::<String>()
    };

    let measured = [("John Doe", 9), ("Jane Doe", 499), ("Jim Doe", 500)];
    for (name, size) in measured {
        let head = probe_scope(name);
        let mut batch = Batch::new();
        for n in 1..=size {
            batch.keep_revision(kept(head.key(), n, &long_text(n)));
        }
        batch.put_scope(head);
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let head = probe_scope(&format!("Other Doe {user:04}"));
            for n in 1..=each {
                batch.keep_revision(kept(head.key(), n, "Big task"));
            }
            batch.put_scope(head);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    sqlx::query("analyze").execute(pool).await.unwrap();

    let toast: String = sqlx::query_scalar(
        "select t.relname::text from pg_class t join pg_class c on c.reltoastrelid = t.oid
         where c.oid = 'sync.text_revisions'::regclass",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let rows_read = "select sum(pg_stat_get_xact_tuples_fetched(indexrelid))::bigint
                     from pg_index where indrelid = 'sync.text_revisions'::regclass";

    let ninety_days = Duration::from_secs(90 * 24 * 60 * 60);
    let budget = RevisionBudget::new(10, 500, ByteCount::new(8 << 20), ninety_days);
    let mut reads = Vec::new();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        for (name, size) in measured {
            vacuum_whole(pool, "sync.text_revisions").await;

            let scope = probe_scope(name).key().clone();
            let added = kept(&scope, size + 1, "Biggest task");
            let replaced = BTreeSet::from([added.key().field().clone()]);
            let prune = BudgetPrune::new(budget, replaced, added.archived_at());
            let mut batch = Batch::new();
            batch.keep_revision(added);
            batch.prune_revisions(RevisionPrune::Within(prune));

            let mut write = store.maintain().await.unwrap();
            let set_plan = format!("set local plan_cache_mode = {plan}");
            sqlx::query(AssertSqlSafe(set_plan)).execute(write.connection()).await.unwrap();
            let entries = IndexReads::new(write.connection(), "sync", &["text_revisions"]).await;
            let chunks = IndexReads::new(write.connection(), "pg_toast", &[&toast]).await;
            let rows: i64 =
                sqlx::query_scalar(rows_read).fetch_one(write.connection()).await.unwrap();
            write.revisions().write(&batch).await.unwrap();
            let entries_after =
                IndexReads::new(write.connection(), "sync", &["text_revisions"]).await;
            let chunks_after = IndexReads::new(write.connection(), "pg_toast", &[&toast]).await;
            let rows_after: i64 =
                sqlx::query_scalar(rows_read).fetch_one(write.connection()).await.unwrap();
            write.rollback().await.unwrap();

            reads.push(format!(
                "{plan}, {size} kept: entries {}, rows {}, chunks {}",
                entries_after.since(&entries),
                rows_after - rows,
                chunks_after.since(&chunks).replace(&toast, "TOAST")
            ));
        }
    }
    reads
}

// A text of 300 versions forgotten, alone, as another is replaced and with 200 more, beside accounts of `each`; none commits.
async fn forgets_beside(store: &PgStore, pool: &PgPool, others: u64, each: u64) -> Vec<String> {
    let card = store.registry().type_decl("card").unwrap();
    let kept = |scope: &ScopeKey, n: u64, rev: u64| {
        let id = RecordId::new(&Json::String(format!("card{n:05}").into())).unwrap();
        let row = RowAddress::new(scope.clone(), RecordKey::new(card.id(), id));
        let title = TextField::new(row, card.field("title").unwrap().id());
        let key = RevisionKey::new(title, Seq::new(rev).unwrap());
        let archived_at = EpochMs::new(1000 + rev).unwrap();
        Revision::new(key, "Big task", archived_at)
    };

    let john = probe_scope("John Doe");
    let mut batch = Batch::new();
    for rev in 1..=300 {
        batch.keep_revision(kept(john.key(), 1, rev));
    }
    for n in 2..=201 {
        batch.keep_revision(kept(john.key(), n, 1));
    }
    batch.put_scope(john.clone());
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let head = probe_scope(&format!("Other Doe {user:04}"));
            for n in 1..=each {
                batch.keep_revision(kept(head.key(), n, 1));
            }
            batch.put_scope(head);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let whole_time = Duration::from_millis(u64::MAX);
    let budget = RevisionBudget::new(10, 500, ByteCount::new(8 << 20), whole_time);
    let forgotten = kept(john.key(), 1, 1).key().field().clone();
    let added = kept(john.key(), 2, 301);
    let forgotten_alone = || {
        let mut batch = Batch::new();
        batch.forget_text(forgotten.clone());
        batch
    };
    let forgotten_beside_a_replaced_one = || {
        let replaced = BTreeSet::from([added.key().field().clone()]);
        let prune = BudgetPrune::new(budget, replaced, added.archived_at());
        let mut batch = forgotten_alone();
        batch.keep_revision(added.clone());
        batch.prune_revisions(RevisionPrune::Within(prune));
        batch
    };
    let all_forgotten = || {
        let mut batch = Batch::new();
        for n in 1..=201 {
            batch.forget_text(kept(john.key(), n, 1).key().field().clone());
        }
        batch
    };

    let rows_read = "select sum(pg_stat_get_xact_tuples_fetched(indexrelid))::bigint
                     from pg_index where indrelid = 'sync.text_revisions'::regclass";
    let mut reads = Vec::new();
    for plan in ["force_custom_plan", "force_generic_plan"] {
        let measured = [
            ("one text's 300 of 500", forgotten_alone()),
            (
                "one text's 300 of 500, another replaced",
                forgotten_beside_a_replaced_one(),
            ),
            ("all 500 of 201 texts", all_forgotten()),
        ];
        for (name, batch) in measured {
            vacuum_whole(pool, "sync.text_revisions").await;

            let mut write = store.maintain().await.unwrap();
            let set_plan = format!("set local plan_cache_mode = {plan}");
            sqlx::query(AssertSqlSafe(set_plan)).execute(write.connection()).await.unwrap();
            let entries = IndexReads::new(write.connection(), "sync", &["text_revisions"]).await;
            let rows: i64 =
                sqlx::query_scalar(rows_read).fetch_one(write.connection()).await.unwrap();
            write.revisions().write(&batch).await.unwrap();
            let entries_after =
                IndexReads::new(write.connection(), "sync", &["text_revisions"]).await;
            let rows_after: i64 =
                sqlx::query_scalar(rows_read).fetch_one(write.connection()).await.unwrap();
            write.rollback().await.unwrap();

            reads.push(format!(
                "{plan}, {name}: entries {}, rows {}",
                entries_after.since(&entries),
                rows_after - rows
            ));
        }
    }
    reads
}

// John's marks opening boards 8, 9 or 6,000 none opens, among 2,001 overlays of his and others', under either plan.
async fn owned_by_ref_reads_beside(
    store: &PgStore,
    pool: &PgPool,
    others: u64,
    each: u64,
) -> Vec<String> {
    let registry = Arc::clone(store.registry());
    let john = AccountId::new("John Doe").unwrap();
    let mark = |overlay: &ScopeHead, n: u64| {
        row_write(
            &registry,
            overlay.key(),
            &format!(
                r#"{{"t": "mark", "id": "tag{n:05}", "f": {{"opens": ["b_{:08x}", "1000:0:r_aaaaaaaaaaaa"]}},
                    "seq": 1, "rc": 1000, "ru": 1000}}"#,
                n % 1000
            ),
        )
    };

    let johns = ScopeHead::overlay(john.clone(), TreeId::new("b_ffff0001").unwrap());
    let mut batch = Batch::new();
    batch.put_scope(probe_tree("John Doe", "b_ffff0001"));
    batch.put_scope(johns.clone());
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let marks: Vec<u64> = (1..=10_000).collect();
    for thousand in marks.chunks(1000) {
        let mut batch = Batch::new();
        for n in thousand {
            batch.put_row(mark(&johns, *n));
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let more_trees: Vec<u64> = (1..=2000).collect();
    for hundreds in more_trees.chunks(500) {
        let mut batch = Batch::new();
        for n in hundreds {
            let tree = format!("b_fffe{n:04x}");
            let overlay = ScopeHead::overlay(john.clone(), TreeId::new(&tree).unwrap());
            batch.put_row(mark(&overlay, 7));
            batch.put_scope(probe_tree("John Doe", &tree));
            batch.put_scope(overlay);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let users: Vec<u64> = (1..=others).collect();
    for hundred in users.chunks(100) {
        let mut batch = Batch::new();
        for user in hundred {
            let tree = format!("b_{user:08x}");
            let overlay = ScopeHead::overlay(
                AccountId::new(&format!("Jane Doe {user:04}")).unwrap(),
                TreeId::new(&tree).unwrap(),
            );
            for n in 1..=each {
                batch.put_row(mark(&overlay, n));
            }
            batch.put_scope(probe_tree("John Doe", &tree));
            batch.put_scope(overlay);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let opens = registry.type_decl("mark").unwrap().field("opens").unwrap();
    let asked: Vec<RecordId> = [8, 9]
        .map(|n| format!("b_{n:08x}"))
        .into_iter()
        .chain((1..=6000).map(|n| format!("b_fffd{n:04x}")))
        .map(|board| RecordId::new(&Json::String(board.into())).unwrap())
        .collect();

    let mut reads = Vec::new();
    for analyzed in [false, true] {
        if analyzed {
            sqlx::query("analyze").execute(pool).await.unwrap();
        }

        for plan in ["force_custom_plan", "force_generic_plan"] {
            let mut read = store.read().await.unwrap();
            let set_plan = format!("set local plan_cache_mode = {plan}");
            sqlx::query(AssertSqlSafe(set_plan)).execute(read.connection()).await.unwrap();

            let before = IndexReads::new(read.connection(), "sync", &["rows", "scopes"]).await;
            let found = read.find_owned_by_ref(&john, opens, &asked).await.unwrap();
            let after = IndexReads::new(read.connection(), "sync", &["rows", "scopes"]).await;
            let measured = after.since(&before);

            let places: Vec<String> = found
                .keys()
                .map(|address| {
                    let tree = address.scope().place().tree().cloned().unwrap();
                    let id = address.key().id().canonical().as_str();
                    format!("{}/{id}", tree.as_str())
                })
                .collect();
            let phase = match analyzed {
                false => ", before analyze",
                true => "",
            };
            reads.push(format!(
                "{plan}{phase}: {} marks, {measured}: {}",
                found.len(),
                places.join(" ")
            ));
        }
    }
    reads
}
