use std::sync::Arc;

use actions::read_tree::ReadTree;
use binding::binding::RoadmapBinding;
use product_roadmap::ids::{AccountId, TreeId};
use product_roadmap::plans::planned::{Caller, Grant};
use product_roadmap::reads::head::Around;
use product_roadmap::reads::reading::TreeRead;
use product_roadmap::records::{Life, MarkStatus};
use sqlx::postgres::PgPoolOptions;
use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::families::admit::AdmitVector;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_postgres::store::PgStore;

use crate::support::{ProjectedAdmission, admit_corpus, public_roadmaps, with_postgres};

// Bob reads Ann's first roadmap, her private one and an absent one, then she reads hers with her guides.
async fn read_counted(stores: &InPostgres, count: u64) -> String {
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
    let read_tree = ReadTree::new(Arc::clone(&store), Arc::clone(binding.codec()));
    let bob = Caller::new(AccountId::new("B"), &[Grant::Read]);
    let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);

    let reads = [
        (&bob, TreeId::derived(1), Around::Tree),
        (&bob, TreeId::derived(0xfff), Around::Tree),
        (&bob, TreeId::derived(0xffff), Around::Tree),
        (&ann, TreeId::derived(1), Around::Account),
    ];
    let mut answers = Vec::new();
    for (caller, tree, around) in reads {
        stores.relay().take();
        let read = read_tree.run(caller, tree, around).await;
        let statements = stores.relay().take_once_idle(store.pool()).await.unwrap().statements();

        let answer = match read {
            Ok(read) => format!("\"{}\"", read.title()),
            Err(failure) => failure.to_string(),
        };
        answers.push(format!("{answer} in {statements} statements"));
    }

    format!("{count} roadmaps: {}", answers.join(", "))
}

// What the roadmaps around a tree decide of its read: title, path, completed steps and what each step opens.
fn answered(read: &TreeRead) -> String {
    let path: Vec<String> = read.path().iter().map(|parent| parent.tree().text()).collect();
    let completed: Vec<&str> = read.completed().iter().map(|step| step.id().as_str()).collect();
    let opened: Vec<String> = read
        .roadmap()
        .steps()
        .iter()
        .filter(|step| step.present())
        .filter_map(|step| {
            let opened = read.opening(step.id())?.tree();
            let counts = read.account().counts(opened)?;
            let title = read.account().title(opened).unwrap_or("");
            let step = step.id().as_str();
            Some(format!(
                "{step} opens {title} {}/{}",
                counts.done(),
                counts.total()
            ))
        })
        .collect();

    format!(
        "{} under [{}], completed [{}], {}",
        read.title(),
        path.join(", "),
        completed.join(", "),
        opened.join(", ")
    )
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_roadmap_closed_to_a_reader_is_no_such_tree_whatever_marks_his_overlay_keeps() {
    with_postgres("read_tree_closed", async |stores, _tables, options| {
        let file = admit_corpus();
        let closed = "a visibility older than the root's changes nothing: a stale public never overrides a newer private";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == closed).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();

        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(4);
        let store = Arc::new(PgStore::new(options.clone(), pool, Arc::clone(binding.registry())));
        let read_tree = ReadTree::new(store, Arc::clone(binding.codec()));
        let learn_rust = TreeId::new("t_0000000000000001").unwrap();

        let bob = Caller::new(AccountId::new("B"), &[Grant::Read]);
        let refused = read_tree.run(&bob, learn_rust, Around::Tree).await.err().map(|failure| failure.to_string());

        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let read = read_tree.run(&ann, learn_rust, Around::Tree).await.unwrap();
        let ann_completed: Vec<&str> =
            read.marked(MarkStatus::Complete).iter().map(|mark| mark.step().as_str()).collect();

        assert_eq!(refused.as_deref(), Some("no tree t_0000000000000001 the caller may read"));
        assert_eq!(ann_completed, ["basics"]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_roadmaps_around_a_tree_answer_as_the_whole_account_does() {
    with_postgres("read_tree_around", async |stores, _tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let _seeded = AdmitVector::new(&file, vector).unwrap().engine(&ProjectedAdmission, stores).await.unwrap();

        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(4);
        let store = Arc::new(PgStore::new(options.clone(), pool, Arc::clone(binding.registry())));
        let read_tree = ReadTree::new(store, Arc::clone(binding.codec()));
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);

        let mut around = Vec::new();
        let mut whole = Vec::new();
        for tree in (1..=4).map(TreeId::derived) {
            around.push(read_tree.run(&ann, tree, Around::Tree).await.map(|read| answered(&read)).ok());
            whole.push(read_tree.run(&ann, tree, Around::Account).await.map(|read| answered(&read)).ok());
        }

        assert_eq!(around, whole);
        assert_eq!(
            around,
            [
                Some("Learn Rust under [], completed [basics], ownership opens ownership 0/2".to_owned()),
                Some("ownership under [t_0000000000000001], completed [], lifetimes opens lifetimes 0/1".to_owned()),
                Some("lifetimes under [t_0000000000000001, t_0000000000000002], completed [], ".to_owned()),
                Some("Reading under [], completed [], rust opens Learn Rust 1/2".to_owned()),
            ]
        );
    })
    .await;
}

// A refusal stops after the head and the meta, closed or absent alike; the owner's guided read takes his rows at once.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_tree_s_read_costs_the_same_whatever_else_its_owner_holds_and_a_closed_tree_costs_what_an_absent_one_does()
 {
    let mut counted = Vec::new();
    for count in [1, 100] {
        let test_name = format!("read_tree_{count}_roadmaps");
        let read = with_postgres(&test_name, async |stores, _tables, _options| {
            read_counted(stores, count).await
        })
        .await;
        counted.push(read);
    }

    assert_eq!(
        counted,
        [
            "1 roadmaps: \"Reading\" in 8 statements, \
             no tree t_0000000000000fff the caller may read in 4 statements, \
             no tree t_000000000000ffff the caller may read in 4 statements, \
             \"Reading\" in 7 statements",
            "100 roadmaps: \"Reading\" in 8 statements, \
             no tree t_0000000000000fff the caller may read in 4 statements, \
             no tree t_000000000000ffff the caller may read in 4 statements, \
             \"Reading\" in 7 statements",
        ]
    );
}
