use std::sync::Arc;

use actions::errors::ReadFailure;
use actions::read_activity::ReadActivity;
use actions::read_gallery::ReadGallery;
use actions::read_progress::ReadProgress;
use actions::read_shared_roadmap::ReadSharedRoadmap;
use binding::binding::RoadmapBinding;
use binding::codec::RecordCodec;
use domain::account::Counts;
use domain::blocks::Blocks;
use domain::deeds::{ActivityRow, Deed, Deeds};
use domain::gallery::{Cover, Fork, Gallery, GalleryAsk, Listing, Ranking};
use domain::ids::{AccountId, StepId, TreeId, TreeSeq};
use domain::reads::activity::ActivityAsk;
use domain::reads::progress::ShownProgress;
use domain::reads::reader::Reader;
use domain::reads::share::Lineage;
use domain::records::{Hue, Visibility};
use domain::time::EpochMillis;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use storage::activity::PgActivity;
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_postgres::store::PgStore;

use crate::support::{ProjectedAdmission, with_postgres};

// Ann's public "Learn to sail" t_…1 marking a complete, its step b opening her complete "Knots" t_…2; her private t_…fff.
fn sailing() -> String {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0000000000000000000000000000000000000000000000000000000000000000";
    let alive = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );
    let tree_scope = |tree: &str, nodes: usize| {
        format!(
            r#""tree:{tree}": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1, "counters": {{"node": {nodes}}},
                "digest": "{zeros}", "governedBy": "acct:A/roadmap#tree#{tree}"}},
              "acct:A/overlay/{tree}": {{"kind": "overlay", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "{zeros}", "governedBy": "tree:{tree}"}}"#
        )
    };
    let mark = |step: &str, status: &str| {
        format!(
            r#"{{"t": "progress", "id": "{step}", "f": {{"mark": [{{"status": "{status}", "outOfOrder": false}}, "{stamp}"]}},
                "seq": 1, "rc": 100, "ru": 100}}"#
        )
    };

    let scopes = [
        format!(
            r#""acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "{zeros}"}}"#
        ),
        tree_scope("t_0000000000000001", 2),
        tree_scope("t_0000000000000002", 1),
        tree_scope("t_0000000000000fff", 1),
    ];
    let rows = [
        format!(
            r#""acct:A/roadmap": [
                {{"t": "tree", "id": "t_0000000000000001", {alive}}},
                {{"t": "tree", "id": "t_0000000000000002", {alive},
                  "f": {{"parent": [{{"tree": "t_0000000000000001", "step": "b"}}, "{stamp}"]}}}},
                {{"t": "tree", "id": "t_0000000000000fff", {alive}}}]"#
        ),
        format!(
            r#""tree:t_0000000000000001": [
                {{"t": "meta", "id": "meta", "f": {{"title": ["Learn to sail", "{stamp}"], "reach": ["public", "{stamp}"]}},
                  "seq": 1, "rc": 100, "ru": 100}},
                {{"t": "node", "id": "a", {alive}, "f": {{"label": ["Big task", "{stamp}"], "ord": ["a0", "{stamp}"],
                  "color": ["sky", "{stamp}"]}}}},
                {{"t": "node", "id": "b", {alive}, "f": {{"label": ["Small task", "{stamp}"], "ord": ["a1", "{stamp}"],
                  "branch": ["t_0000000000000002", "{stamp}"]}}}}],
              "acct:A/overlay/t_0000000000000001": [{}, {}]"#,
            mark("a", "complete"),
            mark("b", "none")
        ),
        format!(
            r#""tree:t_0000000000000002": [
                {{"t": "meta", "id": "meta", "f": {{"title": ["Knots", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}},
                {{"t": "node", "id": "k", {alive}, "f": {{"label": ["Tie a knot", "{stamp}"], "ord": ["a0", "{stamp}"]}}}}],
              "acct:A/overlay/t_0000000000000002": [{}]"#,
            mark("k", "complete")
        ),
        format!(
            r#""tree:t_0000000000000fff": [
                {{"t": "meta", "id": "meta", "f": {{"title": ["Diary", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}},
                {{"t": "node", "id": "a", {alive}, "f": {{"label": ["Secret task", "{stamp}"], "ord": ["a0", "{stamp}"]}}}}],
              "acct:A/overlay/t_0000000000000fff": [{}]"#,
            mark("a", "complete")
        ),
    ];

    format!(
        r#"[{{"name": "Ann learns to sail", "expect": {{}}, "input": {{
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

// Ann's sailing admitted, and a store over the relayed connection that counts each read's statements.
async fn seeded(stores: &InPostgres) -> (Arc<PgStore>, Arc<RecordCodec>) {
    let path = CorpusPath::new("app_reads.json");
    let vectors = sailing();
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
    (store, Arc::clone(binding.codec()))
}

fn shown_marks(shown: &ShownProgress) -> Vec<(&str, &str, String, Option<u64>)> {
    shown
        .marks()
        .iter()
        .map(|mark| {
            (
                mark.step().as_str(),
                mark.status().name(),
                mark.stamp().text(),
                mark.recorded_at().map(EpochMillis::millis),
            )
        })
        .collect()
}

fn listing(tree: u64, owner: &str, title: &str, forks: usize, source: Option<u64>) -> Listing {
    Listing::new(
        TreeId::derived(tree),
        AccountId::new(owner),
        Cover::new(title.to_owned(), Counts::new(1, 3), Some(Hue::Sky)),
        Ranking::new(forks, EpochMillis::new(5000)),
        source.map(TreeId::derived),
        Visibility::Public,
    )
}

async fn put_listings(tables: &PgPool, listings: &[Listing]) {
    let mut connection = tables.acquire().await.unwrap();
    let listed: Vec<&Listing> = listings.iter().collect();
    PgListings::new().put(&mut connection, &listed).await.unwrap();
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn progress_shows_the_owner_his_marks_and_anyone_else_a_step_complete_where_the_roadmap_it_opens_is()
 {
    with_postgres("app_progress", async |stores, _, _| {
        let (store, codec) = seeded(stores).await;
        let progress = ReadProgress::new(Arc::clone(&store), codec);
        let ann = Reader::new(AccountId::new("A"), Blocks::default());
        let bob = Reader::new(AccountId::new("B"), Blocks::default());

        stores.relay().take();
        let private = progress.run(&bob, TreeId::derived(0xfff)).await;
        let statements = stores.relay().take_once_idle(store.pool()).await.unwrap().statements();

        let owners = progress.run(&ann, TreeId::derived(1)).await.unwrap();
        let readers = progress.run(&Reader::Anonymous, TreeId::derived(1)).await.unwrap();
        let absent = progress.run(&ann, TreeId::derived(0xffff)).await;

        let subtrees: Vec<(&StepId, TreeId, usize, usize)> = readers
            .subtrees()
            .iter()
            .map(|subtree| {
                let counts = subtree.counts();
                (
                    subtree.step(),
                    subtree.tree(),
                    counts.done(),
                    counts.total(),
                )
            })
            .collect();
        assert_eq!(
            shown_marks(&owners),
            [
                (
                    "a",
                    "complete",
                    "1000:0:r_aaaaaaaaaaaa".to_owned(),
                    Some(100)
                ),
                ("b", "none", "1000:0:r_aaaaaaaaaaaa".to_owned(), Some(100)),
            ]
        );
        assert_eq!(
            shown_marks(&readers),
            [
                (
                    "a",
                    "complete",
                    "1000:0:r_aaaaaaaaaaaa".to_owned(),
                    Some(100)
                ),
                ("b", "complete", "0:0:".to_owned(), Some(100)),
            ]
        );
        assert_eq!(
            subtrees,
            [(&StepId::new("b").unwrap(), TreeId::derived(2), 1, 1)]
        );
        assert_eq!(owners.subtrees(), readers.subtrees());
        assert!(
            matches!(private, Err(ReadFailure::NoSuchTree(tree)) if tree == TreeId::derived(0xfff))
        );
        assert_eq!(statements, 4);
        assert!(
            matches!(absent, Err(ReadFailure::NoSuchTree(tree)) if tree == TreeId::derived(0xffff))
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn activity_tells_the_latest_rows_after_since_by_the_roadmap_as_it_stands_and_hides_a_closed_tree()
 {
    with_postgres("app_activity", async |stores, tables, _| {
        let (store, codec) = seeded(stores).await;
        let activity = ReadActivity::new(Arc::clone(&store), codec, PgActivity::new());
        let row = |tree: u64, seq: u64, deeds: Vec<Deed>| {
            ActivityRow::new(
                TreeId::derived(tree),
                TreeSeq::new(seq),
                None,
                AccountId::new("A"),
                Deeds::new(deeds),
                EpochMillis::new(seq * 1000),
            )
        };
        let step = |id: &str| StepId::new(id).unwrap();
        let rows = [
            row(1, 1, vec![Deed::StepAdded { step: step("a"), label: "Old task".to_owned() }]),
            row(1, 2, vec![Deed::StepAdded { step: step("gone"), label: "Gone task".to_owned() }]),
            row(1, 3, vec![Deed::StepRemoved { step: step("gone") }]),
            row(1, 4, vec![Deed::Linked { from: step("a"), to: step("b") }, Deed::Linked { from: step("b"), to: step("a") }]),
            row(0xfff, 1, vec![Deed::StepAdded { step: step("a"), label: "Secret task".to_owned() }]),
        ];
        let mut connection = tables.acquire().await.unwrap();
        PgActivity::new().put(&mut connection, &rows.iter().collect::<Vec<_>>()).await.unwrap();
        drop(connection);

        let latest_two = ActivityAsk::new(Some("1"), Some("2")).unwrap();
        let whole = ActivityAsk::new(None, None).unwrap();
        let paged = activity.run(&Reader::Anonymous, TreeId::derived(1), latest_two).await.unwrap();
        let all = activity.run(&Reader::Anonymous, TreeId::derived(1), whole).await.unwrap();
        let closed = activity.run(&Reader::Anonymous, TreeId::derived(0xfff), whole).await;
        let owners = activity.run(&Reader::new(AccountId::new("A"), Blocks::default()), TreeId::derived(0xfff), whole).await.unwrap();

        let told = |events: &[domain::reads::activity::ActivityEvent]| -> Vec<(u64, String, String, String)> {
            events
                .iter()
                .map(|event| {
                    let first = event.first();
                    (
                        event.seq().value(),
                        first.label().to_owned(),
                        first.kind().map_or("", Hue::name).to_owned(),
                        event.summary().to_owned(),
                    )
                })
                .collect()
        };
        assert_eq!(
            told(&paged),
            [
                (3, "gone".to_owned(), "".to_owned(), "removed gone".to_owned()),
                (4, "Small task".to_owned(), "terracotta".to_owned(), "linked 2 links".to_owned()),
            ]
        );
        let seqs: Vec<u64> = all.iter().map(|event| event.seq().value()).collect();
        assert_eq!(seqs, [1, 2, 3, 4]);
        assert_eq!(told(&all)[0], (1, "Big task".to_owned(), "sky".to_owned(), "added Big task".to_owned()));
        assert!(matches!(closed, Err(ReadFailure::NoSuchTree(tree)) if tree == TreeId::derived(0xfff)));
        assert_eq!(told(&owners), [(1, "Secret task".to_owned(), "terracotta".to_owned(), "added Secret task".to_owned())]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_gallery_walks_by_cursor_in_rank_order_naming_sources_and_what_the_asker_owns_and_forked()
 {
    with_postgres("app_gallery", async |stores, tables, _| {
        let (store, codec) = seeded(stores).await;
        let gallery =
            ReadGallery::new(Arc::clone(&store), codec, PgListings::new(), PgForks::new());

        let private = Listing::new(
            TreeId::derived(0xfff),
            AccountId::new("A"),
            Cover::new("Diary".to_owned(), Counts::new(1, 3), None),
            Ranking::new(9, EpochMillis::new(9000)),
            None,
            Visibility::Private,
        );
        put_listings(
            tables,
            &[
                listing(1, "A", "Learn to sail", 1, None),
                listing(0xb1, "B", "Learn to sail", 0, Some(1)),
                listing(0xb2, "B", "Big plan", 2, Some(0xfff)),
                private,
            ],
        )
        .await;
        let fork = Fork::new(
            TreeId::derived(0xb1),
            TreeId::derived(1),
            AccountId::new("B"),
        );
        let mut connection = tables.acquire().await.unwrap();
        PgForks::new().put(&mut connection, &[&fork]).await.unwrap();
        drop(connection);

        let bob = Reader::new(AccountId::new("B"), Blocks::default());
        let one = |cursor: Option<&str>| GalleryAsk::new(Some("1"), cursor).unwrap();
        let mut walked = Vec::new();
        let mut cursor: Option<String> = None;
        // A page past the count of 3 at most, so a cursor that does not advance fails the walk and never hangs it.
        for _ in 0..4 {
            stores.relay().take();
            let page = gallery.run(&bob, one(cursor.as_deref())).await.unwrap();
            let statements =
                stores.relay().take_once_idle(store.pool()).await.unwrap().statements();
            for entry in page.entries() {
                walked.push((
                    entry.listing().tree().text(),
                    entry.mine(),
                    entry.forked(),
                    entry.source_title().map(str::to_owned),
                    page.count(),
                    statements,
                ));
            }
            let Some(next) = page.next_cursor() else {
                break;
            };
            cursor = Some(next.text());
        }
        let anonymous =
            gallery.run(&Reader::Anonymous, GalleryAsk::new(None, None).unwrap()).await.unwrap();

        let anonymously: Vec<(String, bool, bool)> = anonymous
            .entries()
            .iter()
            .map(|entry| (entry.listing().tree().text(), entry.mine(), entry.forked()))
            .collect();
        assert_eq!(
            walked,
            [
                ("t_00000000000000b2".to_owned(), true, false, None, 3, 8),
                ("t_0000000000000001".to_owned(), false, true, None, 3, 5),
                (
                    "t_00000000000000b1".to_owned(),
                    true,
                    false,
                    Some("Learn to sail".to_owned()),
                    3,
                    8
                ),
            ]
        );
        assert_eq!(
            anonymously,
            [
                ("t_00000000000000b2".to_owned(), false, false),
                ("t_0000000000000001".to_owned(), false, false),
                ("t_00000000000000b1".to_owned(), false, false),
            ]
        );
        assert_eq!(anonymous.next_cursor(), None);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_shared_roadmap_is_told_as_anyone_reads_it_and_a_closed_one_in_as_many_statements_as_an_absent_one()
 {
    with_postgres("app_shared", async |stores, tables, _| {
        let (store, codec) = seeded(stores).await;
        let shared = ReadSharedRoadmap::new(Arc::clone(&store), codec, PgForks::new());

        let forks = [0xb1, 0xb2].map(|copy| {
            Fork::new(
                TreeId::derived(copy),
                TreeId::derived(1),
                AccountId::new("B"),
            )
        });
        let mut connection = tables.acquire().await.unwrap();
        PgForks::new().put(&mut connection, &[&forks[0], &forks[1]]).await.unwrap();
        drop(connection);

        let mut told = Vec::new();
        for tree in [1, 2, 0xfff, 0xffff] {
            stores.relay().take();
            let read = shared.run(TreeId::derived(tree)).await;
            let statements =
                stores.relay().take_once_idle(store.pool()).await.unwrap().statements();
            let read = read.map(|shared| {
                let lineage = shared.lineage().clone();
                (
                    shared.title().to_owned(),
                    shared.steps(),
                    shared.forks(),
                    lineage,
                )
            });
            told.push((read.map_err(|failure| failure.to_string()), statements));
        }

        assert_eq!(
            told,
            [
                (
                    Ok(("Learn to sail".to_owned(), 2, 2, Lineage::Original)),
                    11
                ),
                (
                    Err("no tree t_0000000000000002 the caller may read".to_owned()),
                    4
                ),
                (
                    Err("no tree t_0000000000000fff the caller may read".to_owned()),
                    4
                ),
                (
                    Err("no tree t_000000000000ffff the caller may read".to_owned()),
                    4
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_signed_in_stranger_is_shown_a_public_roadmap_as_anyone_is() {
    with_postgres("app_stranger", async |stores, _, _| {
        let (store, codec) = seeded(stores).await;
        let progress = ReadProgress::new(Arc::clone(&store), codec);
        let bob = Reader::new(AccountId::new("B"), Blocks::default());

        let strangers = progress.run(&bob, TreeId::derived(1)).await.unwrap();
        let anyones = progress.run(&Reader::Anonymous, TreeId::derived(1)).await.unwrap();

        assert_eq!(
            shown_marks(&strangers),
            [
                (
                    "a",
                    "complete",
                    "1000:0:r_aaaaaaaaaaaa".to_owned(),
                    Some(100)
                ),
                ("b", "complete", "0:0:".to_owned(), Some(100)),
            ]
        );
        assert_eq!(shown_marks(&strangers), shown_marks(&anyones));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn activity_after_since_holds_only_the_rows_after_it() {
    with_postgres("app_since", async |stores, tables, _| {
        let (store, codec) = seeded(stores).await;
        let activity = ReadActivity::new(Arc::clone(&store), codec, PgActivity::new());

        let rows: Vec<ActivityRow> = (1..=4)
            .map(|seq| {
                let added = Deed::StepAdded {
                    step: StepId::new("a").unwrap(),
                    label: "Big task".to_owned(),
                };
                ActivityRow::new(
                    TreeId::derived(1),
                    TreeSeq::new(seq),
                    None,
                    AccountId::new("A"),
                    Deeds::new(vec![added]),
                    EpochMillis::new(seq * 1000),
                )
            })
            .collect();
        let mut connection = tables.acquire().await.unwrap();
        PgActivity::new().put(&mut connection, &rows.iter().collect::<Vec<_>>()).await.unwrap();
        drop(connection);

        let after_third = ActivityAsk::new(Some("3"), None).unwrap();
        let events =
            activity.run(&Reader::Anonymous, TreeId::derived(1), after_third).await.unwrap();

        let seqs: Vec<u64> = events.iter().map(|event| event.seq().value()).collect();
        assert_eq!(seqs, [4]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_cursor_walks_on_past_its_rank_when_its_listing_moves_up_or_turns_private() {
    with_postgres("app_cursor", async |stores, tables, _| {
        let (store, codec) = seeded(stores).await;
        let gallery =
            ReadGallery::new(Arc::clone(&store), codec, PgListings::new(), PgForks::new());
        put_listings(
            tables,
            &[
                listing(0xa, "A", "Big plan", 1, None),
                listing(0xc, "A", "Middle plan", 0, None),
                listing(0xd, "A", "Small plan", 0, None),
            ],
        )
        .await;

        let two = |cursor: Option<&str>| GalleryAsk::new(Some("2"), cursor).unwrap();
        let ids = |page: &Gallery| -> Vec<String> {
            page.entries().iter().map(|entry| entry.listing().tree().text()).collect()
        };

        let first = gallery.run(&Reader::Anonymous, two(None)).await.unwrap();
        let cursor = first.next_cursor().unwrap().text();

        put_listings(tables, &[listing(0xc, "A", "Middle plan", 2, None)]).await;
        let moved_up = gallery.run(&Reader::Anonymous, two(Some(&cursor))).await.unwrap();

        let unlisted = Listing::new(
            TreeId::derived(0xc),
            AccountId::new("A"),
            Cover::new("Middle plan".to_owned(), Counts::new(1, 3), Some(Hue::Sky)),
            Ranking::new(2, EpochMillis::new(5000)),
            None,
            Visibility::Private,
        );
        put_listings(tables, &[unlisted]).await;
        let turned_private = gallery.run(&Reader::Anonymous, two(Some(&cursor))).await.unwrap();

        assert_eq!(ids(&first), ["t_000000000000000a", "t_000000000000000c"]);
        assert_eq!(cursor, "0.5000.t_000000000000000c");
        assert_eq!(ids(&moved_up), ["t_000000000000000d"]);
        assert_eq!(ids(&turned_private), ["t_000000000000000d"]);
    })
    .await;
}
