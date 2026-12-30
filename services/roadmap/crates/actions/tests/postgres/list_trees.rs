use std::sync::Arc;

use actions::list_trees::ListTrees;
use binding::binding::RoadmapBinding;
use product_roadmap::ids::{AccountId, FolderId};
use product_roadmap::plans::planned::{Caller, Grant};
use product_roadmap::reads::summaries::TreeSummaries;
use sqlx::postgres::PgPoolOptions;
use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_postgres::store::PgStore;

use crate::support::{ProjectedAdmission, admit_corpus, public_roadmaps, with_postgres};

// Each listed roadmap as one line: its id, title, counts, dominant kind, dates and folder.
fn listed_rows(listed: &TreeSummaries) -> Vec<String> {
    listed
        .summaries()
        .iter()
        .map(|summary| {
            let folder = summary.folder().map(|folder| folder.name().text().to_owned());
            format!(
                "{} {:?} {}/{} {:?} created {} updated {} in {:?}",
                summary.tree().text(),
                summary.title(),
                summary.counts().done(),
                summary.counts().total(),
                summary.dominant_kind(),
                summary.created_at().millis(),
                summary.updated_at().millis(),
                folder,
            )
        })
        .collect()
}

// Ann's roots: Big plan written at 100 with a mark cleared at 900, Small plan and Last plan both written at 500.
fn plans() -> String {
    let zeros = "0000000000000000000000000000000000000000000000000000000000000000";
    let plans = [
        (1, "Big plan", 100),
        (2, "Small plan", 500),
        (3, "Last plan", 500),
    ];

    let mut scopes = vec![format!(
        r#""acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
            "digest": "{zeros}"}}"#
    )];
    let mut rows = Vec::new();
    let mut trees = Vec::new();
    for (tree, title, ru) in plans {
        let tree = format!("t_{tree:016x}");
        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let alive = format!(
            r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": {ru}"#
        );
        trees.push(format!(
            r#"{{"t": "tree", "id": "{tree}", "life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100}}"#
        ));
        scopes.push(format!(
            r#""tree:{tree}": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1, "counters": {{"node": 1, "kind": 1}},
                "digest": "{zeros}", "governedBy": "acct:A/roadmap#tree#{tree}"}},
              "acct:A/overlay/{tree}": {{"kind": "overlay", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "{zeros}", "governedBy": "tree:{tree}"}}"#
        ));
        rows.push(format!(
            r#""tree:{tree}": [
                {{"t": "meta", "id": "meta", "f": {{"title": ["{title}", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": {ru}}},
                {{"t": "kind", "id": "build", {alive}, "f": {{"hue": ["olive", "{stamp}"], "label": ["build", "{stamp}"],
                  "description": ["", "{stamp}"], "ord": ["a0", "{stamp}"]}}}},
                {{"t": "node", "id": "a", {alive}, "f": {{"label": ["Big task", "{stamp}"], "ord": ["a0", "{stamp}"],
                  "color": ["olive", "{stamp}"]}}}}]"#
        ));
        if ru == 100 {
            rows.push(format!(
                r#""acct:A/overlay/{tree}": [
                    {{"t": "progress", "id": "a", "f": {{"mark": [{{"status": "none", "outOfOrder": false}}, "{stamp}"]}},
                      "seq": 1, "rc": 900, "ru": 900}}]"#
            ));
        }
    }
    rows.push(format!(r#""acct:A/roadmap": [{}]"#, trees.join(", ")));

    format!(
        r#"[{{"name": "Ann's three plans", "expect": {{}}, "input": {{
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

// Ann's three plans, admitted into the test's store.
async fn seeded_plans(stores: &InPostgres) {
    let path = CorpusPath::new("plans.json");
    let vectors = plans();
    let file = CorpusFile::new(
        path.clone(),
        Document::new(&path, vectors.as_bytes()).unwrap(),
    );
    let vector = &file.vectors().unwrap()[0];
    AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_cleared_mark_is_an_edit_and_roots_written_together_keep_their_id_order() {
    with_postgres("list_trees_plans", async |stores, _tables, options| {
        seeded_plans(stores).await;

        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(4);
        let store = Arc::new(PgStore::new(options.clone(), pool, Arc::clone(binding.registry())));
        let list_trees = ListTrees::new(store, Arc::clone(binding.codec()));

        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let listed = list_trees.run(&ann).await.unwrap();

        assert_eq!(
            listed_rows(&listed),
            [
                r#"t_0000000000000001 "Big plan" 0/1 Some(Olive) created 100 updated 900 in None"#,
                r#"t_0000000000000002 "Small plan" 0/1 Some(Olive) created 100 updated 500 in None"#,
                r#"t_0000000000000003 "Last plan" 0/1 Some(Olive) created 100 updated 500 in None"#,
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_owner_s_standing_roots_are_listed_newest_first_by_the_store_s_stamps_with_their_folder()
 {
    with_postgres("list_trees", async |stores, _tables, options| {
        let file = admit_corpus();
        let filed = "a root moved into a folder is admitted";
        let vector =
            file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == filed).unwrap();
        let _seeded = AdmitVector::new(&file, vector)
            .unwrap()
            .engine(&ProjectedAdmission, stores)
            .await
            .unwrap();

        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(4);
        let store = Arc::new(PgStore::new(
            options.clone(),
            pool,
            Arc::clone(binding.registry()),
        ));
        let list_trees = ListTrees::new(store, Arc::clone(binding.codec()));

        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let listed = list_trees.run(&ann).await.unwrap();

        let rows = listed_rows(&listed);
        let filed: Vec<String> = listed
            .in_folder(FolderId::new("f_0000000000000001").unwrap())
            .unwrap()
            .iter()
            .map(|summary| summary.tree().text())
            .collect();
        let unknown_folder = listed.in_folder(FolderId::new("f_00000000000000ff").unwrap());
        assert_eq!(
            rows,
            [
                r#"t_0000000000000004 "Reading" 0/3 Some(Terracotta) created 800 updated 800 in Some("Work")"#,
                r#"t_0000000000000001 "Learn Rust" 1/2 Some(Terracotta) created 100 updated 400 in None"#,
            ]
        );
        assert_eq!(filed, ["t_0000000000000004"]);
        assert_eq!(unknown_folder, None);
    })
    .await;
}

// Ann's `count` public roadmaps and her private one listed: how many and the statements the listing sent.
async fn listed_counted(stores: &InPostgres, count: u64) -> String {
    let path = CorpusPath::new("reads.json");
    let vectors = public_roadmaps(count);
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
    let list_trees = ListTrees::new(Arc::clone(&store), Arc::clone(binding.codec()));
    let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);

    stores.relay().take();
    let listed = list_trees.run(&ann).await.unwrap();
    let statements = stores.relay().take_once_idle(store.pool()).await.unwrap().statements();

    format!(
        "{count} roadmaps: {} listed in {statements} statements",
        listed.summaries().len()
    )
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_list_costs_the_same_statements_whatever_the_account_holds() {
    let mut counted = Vec::new();
    for count in [1, 100] {
        let test_name = format!("list_trees_{count}_roadmaps");
        let listed = with_postgres(&test_name, async |stores, _tables, _options| {
            listed_counted(stores, count).await
        })
        .await;
        counted.push(listed);
    }

    assert_eq!(
        counted,
        [
            "1 roadmaps: 2 listed in 4 statements",
            "100 roadmaps: 101 listed in 4 statements"
        ]
    );
}
