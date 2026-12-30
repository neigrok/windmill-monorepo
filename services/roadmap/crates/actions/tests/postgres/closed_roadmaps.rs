use std::collections::BTreeSet;
use std::sync::Arc;

use actions::calls::ServerCalls;
use actions::close_roadmap::CloseRoadmap;
use actions::errors::{CallFailure, ClosingFailure};
use actions::reopen_roadmap::ReopenRoadmap;
use binding::binding::RoadmapBinding;
use binding::calls::built::{BuiltCall, CallAnswer};
use binding::stored_headings::StoredHeadings;
use domain::ids::{AccountId, RequestId, TreeId};
use domain::records::Visibility;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::batch::PgBatchWriter;
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use sync_postgres::store::PgStore;
use sync_server::ports::store::Store;
use sync_server::threads::{CallCeiling, CallPlace};

use crate::support::{EngineCalls, admit_as, anns_roadmap, engine, json, tree, with_postgres};

// An engine that takes no call, as one that stops does.
struct NoCalls;

impl ServerCalls for NoCalls {
    async fn call<C: BuiltCall + 'static>(
        &self,
        _caller: &AccountId,
        _request: Option<&RequestId>,
        _call: Arc<C>,
        _place: Arc<CallPlace>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        Err(CallFailure::Declined)
    }
}

fn store(options: &PgConnectOptions) -> Arc<PgStore> {
    let binding = RoadmapBinding::new().unwrap();
    let pool = PgPoolOptions::new().max_connections(2);
    Arc::new(PgStore::new(
        options.clone(),
        pool,
        Arc::clone(binding.registry()),
    ))
}

fn close<C: ServerCalls>(
    options: &PgConnectOptions,
    calls: C,
) -> CloseRoadmap<PgStore, C, PgBatchWriter> {
    CloseRoadmap::new(
        store(options),
        calls,
        Arc::clone(RoadmapBinding::new().unwrap().codec()),
        PgBatchWriter::tables(),
        Arc::new(MemoryClock::new(EpochMs::new(10_000).unwrap())),
        Arc::new(CallCeiling::new(8)),
    )
}

fn reopen<C: ServerCalls>(
    options: &PgConnectOptions,
    calls: C,
) -> ReopenRoadmap<PgStore, C, PgBatchWriter> {
    ReopenRoadmap::new(
        store(options),
        calls,
        Arc::clone(RoadmapBinding::new().unwrap().codec()),
        PgBatchWriter::tables(),
        Arc::new(CallCeiling::new(8)),
    )
}

// How far Ann's root and the two subtrees under it are shown.
async fn reaches(options: &PgConnectOptions) -> Vec<Visibility> {
    let binding = RoadmapBinding::new().unwrap();
    let branch: BTreeSet<TreeId> = [1, 2, 3].map(TreeId::derived).into();

    let store = store(options);
    let mut read = store.read().await.unwrap();
    let headings = StoredHeadings::find(binding.codec(), &mut read, &branch).await.unwrap();
    headings.into_headings().iter().map(|heading| heading.reach()).collect()
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_closing_cut_short_before_its_call_holds_whatever_the_owner_shares_next_and_ends_when_asked_again_as_an_opening_does()
 {
    with_postgres("closed_roadmaps", async |stores, _tables, options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let deepest = tree("t_0000000000000003");
        let shared = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"visibility": ["public", null]}}]}"#;

        let cut_short = close(options, NoCalls).run(deepest).await;
        let after_the_cut = reaches(options).await;
        admit_as(&engine, "A", &json(shared)).await;
        let after_sharing = reaches(options).await;

        let opening_cut_short = reopen(options, NoCalls).run(deepest).await;
        let after_the_opening_s_cut = reaches(options).await;
        reopen(options, EngineCalls::new(&engine)).run(deepest).await.unwrap();
        let after_the_opening = reaches(options).await;

        close(options, EngineCalls::new(&engine)).run(deepest).await.unwrap();
        let after_the_closing = reaches(options).await;
        let nobodys =
            close(options, EngineCalls::new(&engine)).run(tree("t_0000000000000009")).await;

        let public = [Visibility::Public; 3];
        let private = [Visibility::Private; 3];
        let cut = |cut: &Result<(), ClosingFailure>| {
            matches!(cut, Err(ClosingFailure::Call(CallFailure::Declined)))
        };
        assert!(cut(&cut_short) && cut(&opening_cut_short));
        assert_eq!([after_the_cut, after_sharing], [public, private]);
        assert_eq!(
            [after_the_opening_s_cut, after_the_opening],
            [private, public]
        );
        assert_eq!(after_the_closing, private);
        assert!(
            matches!(nobodys, Err(ClosingFailure::NoSuchTree(tree)) if tree == TreeId::derived(9))
        );
    })
    .await;
}
