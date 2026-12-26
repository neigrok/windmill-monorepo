use std::sync::Arc;
use std::time::Duration;

use actions::refresh_listing::RefreshListing;
use binding::binding::RoadmapBinding;
use product_roadmap::gallery::Fork;
use product_roadmap::ids::{AccountId, TreeId};
use product_roadmap::refresh::Staleness;
use product_roadmap::time::EpochMillis;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_core::id::{AccountId as EngineAccount, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_postgres::store::PgStore;
use sync_server::actions::erase_account::EraseAccount;
use sync_server::ports::product::Origin;
use sync_server::ports::store::{ReadTransaction, Store, WriteTransaction};

use crate::support::{ProjectedAdmission, Worker, admit_corpus, with_postgres};

// Ann's titled roadmaps 1 to `count`: the first of three steps, every other of `steps`, `openers` of them opening it.
fn roadmaps(count: u64, steps: usize, openers: u64) -> String {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0000000000000000000000000000000000000000000000000000000000000000";
    let alive = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );

    let mut scopes = vec![format!(
        r#""acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
            "digest": "{zeros}"}}"#
    )];
    let mut rows = Vec::new();
    let mut trees = Vec::new();
    for number in 1..=count {
        let tree = format!("t_{number:016x}");
        let step_count = match number {
            1 => 3,
            _ => steps,
        };
        let more_steps: String = (3..step_count)
            .map(|step| {
                format!(
                    r#", {{"t": "node", "id": "n{step}", {alive}, "f": {{"label": ["Task {step}", "{stamp}"], "ord": ["b{step:04}", "{stamp}"]}}}}"#
                )
            })
            .collect();
        let pointer = match (2..=openers + 1).contains(&number) {
            true => format!(
                r#", {{"t": "pointer", "id": "b", "life": ["alive", "{stamp}"], "seq": 1, "rc": 100, "ru": 100,
                  "f": {{"opens": ["t_0000000000000001", "{stamp}"]}}}}"#
            ),
            false => String::new(),
        };
        trees.push(format!(r#"{{"t": "tree", "id": "{tree}", {alive}}}"#));
        scopes.push(format!(
            r#""tree:{tree}": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1, "counters": {{"node": {step_count}}},
                "digest": "{zeros}", "governedBy": "acct:A/roadmap#tree#{tree}"}},
              "acct:A/overlay/{tree}": {{"kind": "overlay", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "{zeros}", "governedBy": "tree:{tree}"}}"#
        ));
        rows.push(format!(
            r#""tree:{tree}": [
                {{"t": "meta", "id": "meta", "f": {{"title": ["Reading", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}},
                {{"t": "node", "id": "a", {alive}, "f": {{"label": ["Big task", "{stamp}"], "ord": ["a0", "{stamp}"]}}}},
                {{"t": "node", "id": "b", {alive}, "f": {{"label": ["Small task", "{stamp}"], "ord": ["a1", "{stamp}"]}}}},
                {{"t": "node", "id": "c", {alive}, "f": {{"label": ["Last task", "{stamp}"], "ord": ["a2", "{stamp}"]}}}},
                {{"t": "node", "id": "d", "life": ["dead", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100,
                  "f": {{"label": ["Gone task", "{stamp}"], "ord": ["a3", "{stamp}"]}}}}{more_steps}],
              "acct:A/overlay/{tree}": [
                {{"t": "progress", "id": "a", "f": {{"mark": [{{"status": "complete", "outOfOrder": false}}, "{stamp}"]}},
                  "seq": 1, "rc": 100, "ru": 100}}{pointer}]"#
        ));
    }
    rows.push(format!(r#""acct:A/roadmap": [{}]"#, trees.join(", ")));

    format!(
        r#"[{{"name": "Ann's {count} roadmaps", "expect": {{}}, "input": {{
            "state": {{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}}, "accounts": {{"A": {{"name": "Ann"}}}},
                "scopes": {{{}}}, "rows": {{{}}}}},
            "origin": {{"kind": "replica", "account": "A", "replica": "rp_0000000000000000000000000000000a", "n": 1}},
            "intent": {{"scope": "self/roadmap", "d": []}},
            "serverNow": 10000
        }}}}]"#,
        scopes.join(", "),
        rows.join(", ")
    )
}

// Ann's `count` roadmaps admitted, then her first one refreshed: what that refresh alone sent, and its listing.
async fn refreshed_counted(
    stores: &InPostgres,
    tables: &PgPool,
    count: u64,
    steps: usize,
    openers: u64,
) -> String {
    let path = CorpusPath::new("listings.json");
    let vectors = roadmaps(count, steps, openers);
    let file = CorpusFile::new(
        path.clone(),
        Document::new(&path, vectors.as_bytes()).unwrap(),
    );
    let vector = &file.vectors().unwrap()[0];
    let _seeded =
        AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();

    let binding = RoadmapBinding::new().unwrap();
    let relayed = stores.relay().options().clone();
    let store = Arc::new(PgStore::new(
        relayed,
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    ));
    let refresh = RefreshListing::new(
        Arc::clone(&store),
        Arc::clone(binding.codec()),
        PgRefreshes::new(),
        PgForks::new(),
        PgBatchWriter::tables(),
    );
    mark_stale(tables, &[(1, Staleness::Counted)]).await;

    stores.relay().take();
    refresh.run(TreeId::derived(1)).await.unwrap();
    let sent = stores.relay().take_once_idle(store.pool()).await.unwrap();

    let listed: Vec<String> = listings(tables)
        .await
        .into_iter()
        .map(|(tree, owner, title, done, total, ..)| {
            format!("{tree} of {owner}, {title} {done}/{total}")
        })
        .collect();
    format!(
        "{count} roadmaps, {openers} open it: {} statements, {} rows, {}",
        sent.statements(),
        sent.rows(),
        listed.join(", ")
    )
}

async fn listings(tables: &PgPool) -> Vec<(String, String, String, i64, i64, i64, i64, String)> {
    sqlx::query_as(
        "select tree, owner, title, done, total, forks, updated_at, reach from roadmap.listings order by tree",
    )
    .fetch_all(tables)
    .await
    .unwrap()
}

async fn stale(tables: &PgPool) -> Vec<String> {
    sqlx::query_scalar("select tree from roadmap.refreshes where state <> 'fresh' order by tree")
        .fetch_all(tables)
        .await
        .unwrap()
}

async fn mark_stale(tables: &PgPool, trees: &[(u64, Staleness)]) {
    let marks: Vec<(TreeId, Staleness)> =
        trees.iter().map(|(tree, staleness)| (TreeId::derived(*tree), *staleness)).collect();
    let mut connection = tables.acquire().await.unwrap();
    PgRefreshes::new().mark_stale(&mut connection, &marks).await.unwrap();
}

async fn put_fork(tables: &PgPool, fork: &Fork) {
    let mut connection = tables.acquire().await.unwrap();
    PgForks::new().put(&mut connection, &[fork]).await.unwrap();
}

fn reading(forks: i64) -> (String, String, String, i64, i64, i64, i64, String) {
    (
        "t_0000000000000004".to_owned(),
        "A".to_owned(),
        "Reading".to_owned(),
        0,
        3,
        forks,
        100,
        "private".to_owned(),
    )
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_subtree_s_mark_passes_up_to_every_root_that_opens_it_and_a_fork_counts_while_it_lives() {
    with_postgres("worker_passes_up", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        mark_stale(tables, &[(3, Staleness::Counted)]).await;
        worker.refresh_every_stale().await;
        let passed_up = listings(tables).await;

        let fork = Fork::new(TreeId::derived(0xaa), TreeId::derived(4), AccountId::new("B"));
        put_fork(tables, &fork).await;
        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let forked = listings(tables).await;

        let mut connection = tables.acquire().await.unwrap();
        PgForks::new().remove(&mut connection, &[fork.fork()]).await.unwrap();
        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let unforked = listings(tables).await;

        assert_eq!(passed_up, [reading(0)]);
        assert_eq!(forked, [reading(1)]);
        assert_eq!(unforked, [reading(0)]);
        assert_eq!(stale(tables).await, Vec::<String>::new());
    })
    .await;
}

// A refresh reads a row for each other tree and its waves in fixed statements; each root it marks is a write more.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refresh_reads_a_row_for_each_other_tree_and_waves_of_fixed_statements_however_many_open_it()
 {
    let mut refreshed = Vec::new();
    for (count, openers) in [(1, 0), (101, 0), (101, 100)] {
        let test_name = format!("refresh_{count}_roadmaps_{openers}_openers");
        let counted = with_postgres(&test_name, async |stores, tables, _options| {
            refreshed_counted(stores, tables, count, 50, openers).await
        })
        .await;
        refreshed.push(counted);
    }

    assert_eq!(
        refreshed,
        [
            "1 roadmaps, 0 open it: 14 statements, 17 rows, t_0000000000000001 of A, Reading 1/3",
            "101 roadmaps, 0 open it: 14 statements, 117 rows, t_0000000000000001 of A, Reading 1/3",
            "101 roadmaps, 100 open it: 117 statements, 5817 rows, t_0000000000000001 of A, Reading 1/3",
        ]
    );
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_worker_claims_the_longest_stale_listing_first() {
    with_postgres("worker_claim_order", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        mark_stale(tables, &[(1, Staleness::Shown)]).await;
        mark_stale(tables, &[(4, Staleness::Counted)]).await;

        let now = EpochMillis::new(10_000);
        let first = worker.claim().run(now).await.unwrap().map(|claimed| claimed.tree());
        let second = worker.claim().run(now).await.unwrap().map(|claimed| claimed.tree());
        let third = worker.claim().run(now).await.unwrap().map(|claimed| claimed.tree());

        assert_eq!([first, second, third], [Some(TreeId::derived(4)), Some(TreeId::derived(1)), None]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_root_s_death_deletes_its_listing() {
    with_postgres("worker_root_death", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let listed = listings(tables).await;

        let death = r#"{"scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000004", "born": "1500:0:r_aaaaaaaaaaaa", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#;
        let death = Json::parse(death.as_bytes()).unwrap();
        let ann = EngineAccount::new("A").unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let admitted = SentIntent::new(&ann, &replica, &death).admit(seeded.engine()).await;
        let marked = stale(tables).await;
        worker.refresh_every_stale().await;

        let ok = Json::parse(br#"{"s": "ok", "seq": 7}"#).unwrap();
        assert_eq!(AdmitVector::answer(&admitted), (Box::from("result"), ok));
        assert_eq!(listed, [reading(0)]);
        assert_eq!(marked, ["t_0000000000000004"]);
        assert_eq!(listings(tables).await, []);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn of_two_workers_refreshing_one_stale_listing_one_writes_it_and_the_other_finds_it_fresh() {
    with_postgres("worker_race", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let first = Worker::new(options);
        let second = Worker::new(options);

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        let (first_run, second_run) =
            tokio::join!(first.refresh().run(TreeId::derived(4)), second.refresh().run(TreeId::derived(4)));
        first_run.unwrap();
        second_run.unwrap();

        let version: i64 = sqlx::query_scalar("select version from roadmap.refreshes where tree = 't_0000000000000004'")
            .fetch_one(tables)
            .await
            .unwrap();
        let versions_drawn: i64 = sqlx::query_scalar("select last_value from roadmap.refresh_versions")
            .fetch_one(tables)
            .await
            .unwrap();

        assert_eq!([version, versions_drawn], [2, 2]);
        assert_eq!(listings(tables).await, [reading(0)]);
        assert_eq!(stale(tables).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refresh_moved_between_its_read_and_its_write_is_refused_and_reads_again() {
    with_postgres("worker_forced_retry", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);
        mark_stale(tables, &[(4, Staleness::Shown)]).await;

        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(2);
        let store = PgStore::new(options.clone(), pool, Arc::clone(binding.registry()));
        let epoch = store.read().await.unwrap().find_epoch().await.unwrap();
        let held = store.write(&EngineAccount::new("A").unwrap(), &epoch).await.unwrap();

        let other_writer = async {
            loop {
                let waiting: i64 =
                    sqlx::query_scalar("select count(*) from pg_locks where locktype = 'advisory' and not granted")
                        .fetch_one(tables)
                        .await
                        .unwrap();
                if waiting > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }

            let fork = Fork::new(TreeId::derived(0xaa), TreeId::derived(4), AccountId::new("B"));
            put_fork(tables, &fork).await;
            mark_stale(tables, &[(4, Staleness::Shown)]).await;
            held.rollback().await.unwrap();
        };
        let (refreshed, ()) = tokio::join!(worker.refresh().run(TreeId::derived(4)), other_writer);
        refreshed.unwrap();

        assert_eq!(listings(tables).await, [reading(1)]);
        assert_eq!(stale(tables).await, Vec::<String>::new());
    })
    .await;
}

// A headless tree's refresh goes with its listing alone; another's is read again once a birth moves it meanwhile.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_headless_tree_s_refresh_is_forgotten_at_its_version_and_one_born_meanwhile_is_refreshed()
{
    with_postgres("worker_forget", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        let leftover = Fork::new(TreeId::derived(0x98), TreeId::derived(4), AccountId::new("B"));
        put_fork(tables, &leftover).await;
        mark_stale(tables, &[(0x98, Staleness::Shown)]).await;
        worker.refresh().run(TreeId::derived(0x98)).await.unwrap();
        let forks_left: Vec<String> =
            sqlx::query_scalar("select fork from roadmap.forks").fetch_all(tables).await.unwrap();
        let refreshes_left: Vec<String> =
            sqlx::query_scalar("select tree from roadmap.refreshes").fetch_all(tables).await.unwrap();

        mark_stale(tables, &[(0x99, Staleness::Shown)]).await;
        let mut tool = tables.acquire().await.unwrap();
        sqlx::query("select pg_advisory_lock(hashtext('serve'), hashtext('sync'))").execute(&mut *tool).await.unwrap();
        let born_meanwhile = async {
            loop {
                let waiting: i64 =
                    sqlx::query_scalar("select count(*) from pg_locks where locktype = 'advisory' and not granted")
                        .fetch_one(tables)
                        .await
                        .unwrap();
                if waiting > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }

            sqlx::query(
                "insert into sync.scopes (key, kind, owner, tree, governor_scope, governor_type, state, seq, counters,
                   digest, open, clock_ms)
                 select 'tree:t_0000000000000099', kind, owner, 't_0000000000000099', governor_scope, governor_type,
                   state, seq, counters, digest, open, clock_ms
                 from sync.scopes where key = 'tree:t_0000000000000004'",
            )
            .execute(tables)
            .await
            .unwrap();
            mark_stale(tables, &[(0x99, Staleness::Shown)]).await;
            sqlx::query("select pg_advisory_unlock(hashtext('serve'), hashtext('sync'))")
                .execute(&mut *tool)
                .await
                .unwrap();
        };
        let (refreshed, ()) = tokio::join!(worker.refresh().run(TreeId::derived(0x99)), born_meanwhile);
        refreshed.unwrap();
        let refreshes: Vec<String> =
            sqlx::query_scalar("select tree || ' ' || state from roadmap.refreshes").fetch_all(tables).await.unwrap();

        assert_eq!(forks_left, ["t_0000000000000098"]);
        assert_eq!(refreshes_left, Vec::<String>::new());
        assert_eq!(refreshes, ["t_0000000000000099 fresh"]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refresh_racing_its_owner_s_erasure_leaves_no_listing_and_one_of_its_gone_tree_no_refresh()
 {
    with_postgres("worker_erasure", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);
        mark_stale(tables, &[(4, Staleness::Shown)]).await;

        let ann = EngineAccount::new("A").unwrap();
        let (refreshed, erased) =
            tokio::join!(worker.refresh().run(TreeId::derived(4)), seeded.engine().erase_account(&ann));
        refreshed.unwrap();
        erased.unwrap();
        let left = listings(tables).await;

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let refreshes: Vec<String> =
            sqlx::query_scalar("select tree from roadmap.refreshes").fetch_all(tables).await.unwrap();

        assert_eq!(left, []);
        assert_eq!(listings(tables).await, []);
        assert_eq!(refreshes, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refresh_before_and_after_the_erasure_s_close_leaves_no_listing() {
    with_postgres("worker_erasure_orders", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);
        let ann = EngineAccount::new("A").unwrap();

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let listed_before = listings(tables).await;

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        EraseAccount::new(seeded.engine()).close(&ann).await.unwrap();
        let left_by_close = listings(tables).await;

        worker.refresh().run(TreeId::derived(4)).await.unwrap();
        let left_by_refresh = listings(tables).await;

        assert_eq!(listed_before, [reading(0)]);
        assert_eq!(left_by_close, []);
        assert_eq!(left_by_refresh, []);
        assert_eq!(stale(tables).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_erased_forker_takes_its_forks_and_its_source_s_listing_counts_one_fewer() {
    with_postgres("worker_erased_forker", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        let fork = Fork::new(TreeId::derived(0xaa), TreeId::derived(4), AccountId::new("B"));
        put_fork(tables, &fork).await;
        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let forked = listings(tables).await;

        seeded.engine().erase_account(&EngineAccount::new("B").unwrap()).await.unwrap();
        let marked = stale(tables).await;
        worker.refresh_every_stale().await;

        let forks: Vec<String> = sqlx::query_scalar("select fork from roadmap.forks").fetch_all(tables).await.unwrap();
        assert_eq!(forked, [reading(1)]);
        assert_eq!(marked, ["t_0000000000000004"]);
        assert_eq!(forks, Vec::<String>::new());
        assert_eq!(listings(tables).await, [reading(0)]);
        assert_eq!(stale(tables).await, Vec::<String>::new());
    })
    .await;
}
