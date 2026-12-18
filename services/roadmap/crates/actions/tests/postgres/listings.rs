use domain::gallery::Fork;
use domain::ids::{AccountId, TreeId};
use domain::refresh::Staleness;
use sqlx::PgPool;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use sync_conformance::families::admit::AdmitVector;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId as EngineAccount, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;

use crate::support::{ProjectedAdmission, Worker, admit_corpus, with_postgres};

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

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_subtree_s_mark_passes_up_to_every_root_that_opens_it_and_a_fork_counts_while_it_lives() {
    with_postgres("worker_passes_up", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let admission = AdmitVector::new(&file, vector).unwrap();
        let _seeded = admission.engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        mark_stale(tables, &[(3, Staleness::Counted)]).await;
        worker.refresh_every_stale().await;
        let passed_up = listings(tables).await;

        let fork = Fork::new(TreeId::derived(0xaa), TreeId::derived(4), AccountId::new("B"));
        let mut connection = tables.acquire().await.unwrap();
        PgForks::new().put(&mut connection, &[&fork]).await.unwrap();
        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let forked = listings(tables).await;

        PgForks::new().remove(&mut connection, &[fork.fork()]).await.unwrap();
        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let unforked = listings(tables).await;

        let reading = |forks: i64| {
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
        };
        assert_eq!(passed_up, [reading(0)]);
        assert_eq!(forked, [reading(1)]);
        assert_eq!(unforked, [reading(0)]);
        assert_eq!(stale(tables).await, Vec::<String>::new());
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
        let admission = AdmitVector::new(&file, vector).unwrap();
        let seeded = admission.engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);

        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;
        let listed = listings(tables).await.len();

        let death = r#"{"scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000004", "born": "1500:0:r_aaaaaaaaaaaa", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#;
        let death = Json::parse(death.as_bytes()).unwrap();
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let caller = EngineAccount::new("A").unwrap();
        let now = EpochMs::new(10_000).unwrap();
        let admitted = seeded.engine().admit(&caller, &replica, IntentNumber::new(1).unwrap(), &death, now).await;
        let marked = stale(tables).await;
        worker.refresh_every_stale().await;

        assert!(format!("{admitted:?}").starts_with("Ok(Answered(Ok {"), "{admitted:?}");
        assert_eq!(listed, 1);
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
        let admission = AdmitVector::new(&file, vector).unwrap();
        let _seeded = admission.engine(&ProjectedAdmission, stores).await.unwrap();
        let first = Worker::new(options);
        let second = Worker::new(options);
        mark_stale(tables, &[(4, Staleness::Shown)]).await;

        let (first_run, second_run) =
            tokio::join!(first.refresh().run(TreeId::derived(4)), second.refresh().run(TreeId::derived(4)));
        let versions: i64 = sqlx::query_scalar("select version from roadmap.refreshes where tree = 't_0000000000000004'")
            .fetch_one(tables)
            .await
            .unwrap();
        let marked_at: i64 = sqlx::query_scalar("select last_value from roadmap.refresh_versions")
            .fetch_one(tables)
            .await
            .unwrap();

        assert!(first_run.is_ok() && second_run.is_ok(), "{first_run:?} {second_run:?}");
        assert_eq!(versions, marked_at);
        assert_eq!(marked_at, 2);
        assert_eq!(listings(tables).await.len(), 1);
        assert_eq!(stale(tables).await, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_refresh_racing_its_owner_s_erasure_leaves_no_listing_of_the_owner() {
    with_postgres("worker_erasure", async |stores, tables, options| {
        let file = admit_corpus();
        let recoloured = "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none";
        let vector = file.vectors().unwrap().iter().find(|vector| vector.name().as_str() == recoloured).unwrap();
        let admission = AdmitVector::new(&file, vector).unwrap();
        let seeded = admission.engine(&ProjectedAdmission, stores).await.unwrap();
        let worker = Worker::new(options);
        mark_stale(tables, &[(4, Staleness::Shown)]).await;

        let caller = EngineAccount::new("A").unwrap();
        let (refreshed, erased) =
            tokio::join!(worker.refresh().run(TreeId::derived(4)), seeded.engine().erase_account(&caller));
        let left = listings(tables).await;
        mark_stale(tables, &[(4, Staleness::Shown)]).await;
        worker.refresh_every_stale().await;

        assert!(refreshed.is_ok(), "{refreshed:?}");
        assert!(erased.is_ok(), "{erased:?}");
        assert_eq!(left, []);
        assert_eq!(listings(tables).await, []);
    })
    .await;
}
