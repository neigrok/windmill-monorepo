use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use actions::calls::ServerCalls;
use actions::errors::{CallFailure, ForkFailure};
use actions::fork_tree::ForkTree;
use binding::binding::{RoadmapBinding, RoadmapElsewhere, RoadmapProjection};
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::codec::{RecordCodec, RoadmapType};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::errors::CallRefusal;
use binding::rules::RoadmapRules;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::errors::{Capacity, ForkError};
use domain::ids::{AccountId, Entropy, IdSeed, RequestId, StepId, TreeId};
use domain::plans::fork::{ForkRequest, Forked};
use domain::plans::planned::Grant;
use domain::records::Parent;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use sync_conformance::families::admit::AdmitProduct;
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId as EngineAccount;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::state::KeptSection;
use sync_postgres::store::PgStore;
use sync_server::errors::{RuleError, StoreFault, TransientCause};
use sync_server::ports::call::{Built, CallAdmits, FixedIntent, InOrder, Initial, IntentBuilder};
use sync_server::ports::product::Locked;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::support::{ProjectedAdmission, with_postgres};

type Projection = RoadmapProjection<PgActivity, PgForks, PgBatchWriter>;
type Engine<'c> = CorpusEngine<
    'c,
    InPostgres,
    RoadmapRules,
    RoadmapCommands,
    RoadmapInverses,
    RoadmapElsewhere,
    Projection,
    KeptSection,
>;

// The engine's calls on a test engine of its own, as the service runs them on its threads.
struct EngineCalls<'e, 'c> {
    engine: &'e Engine<'c>,
    codec: Arc<RecordCodec>,
}

impl ServerCalls for EngineCalls<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        let caller = EngineAccount::new(caller.as_str()).unwrap();
        let admits = BuiltAdmits::new(&self.codec, &*call);
        let request = request.map(RequestId::as_str);
        let args = call.args();

        let called = self.engine.engine().call(&caller, request, call.tool(), &args, &admits);
        let admitted = called.await.map_err(CallFailure::Call)?;
        Ok(admits.answer(&admitted))
    }
}

// Admits Ann's intent before the first call, as her write would land between the fork's read and its lock.
struct RacingCalls<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    race: Json,
    raced: AtomicBool,
}

impl ServerCalls for RacingCalls<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        if !self.raced.swap(true, Ordering::SeqCst) {
            admit_as(self.calls.engine, "A", &self.race).await;
        }

        self.calls.call(caller, request, call).await
    }
}

// Cuts the first call short at its third admit, as a crash would, then kills Ann's tree and lets its lease lapse.
struct StallingCalls<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    killed: TreeId,
    stalled: AtomicBool,
}

impl ServerCalls for StallingCalls<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        if self.stalled.swap(true, Ordering::SeqCst) {
            return self.calls.call(caller, request, call).await;
        }

        let engine_caller = EngineAccount::new(caller.as_str()).unwrap();
        let admits = StallingAdmits {
            admits: BuiltAdmits::new(&self.calls.codec, &*call),
            stall_at: 2,
        };
        let request = request.map(RequestId::as_str);
        let args = call.args();
        let called =
            self.calls.engine.engine().call(&engine_caller, request, call.tool(), &args, &admits);
        let failed = called.await.unwrap_err();

        let death = format!(
            r#"{{"scope": "self/roadmap", "d": [{{"t": "tree", "id": "{}", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", null]}}]}}"#,
            self.killed.text()
        );
        admit_as(
            self.calls.engine,
            "A",
            &Json::parse(death.as_bytes()).unwrap(),
        )
        .await;
        self.calls.engine.wall().set(EpochMs::new(100_000).unwrap());
        Err(CallFailure::Call(failed))
    }
}

struct StallingAdmits<'c, C> {
    admits: BuiltAdmits<'c, C>,
    stall_at: usize,
}

impl<'c, T, C: BuiltCall> CallAdmits<T> for StallingAdmits<'c, C> {
    type Builder = Stalling<<BuiltAdmits<'c, C> as CallAdmits<T>>::Builder>;

    fn first(&self) -> Self::Builder {
        Stalling::Admit(CallAdmits::<T>::first(&self.admits))
    }

    fn next(&self, results: &[Json]) -> Option<Self::Builder> {
        let next = CallAdmits::<T>::next(&self.admits, results)?;
        if results.len() == self.stall_at {
            return Some(Stalling::Stall(next));
        }
        Some(Stalling::Admit(next))
    }
}

enum Stalling<B> {
    Admit(B),
    Stall(B),
}

impl<T, B: IntentBuilder<T>> IntentBuilder<T> for Stalling<B> {
    fn initial(&self) -> Initial<'_> {
        match self {
            Self::Admit(builder) | Self::Stall(builder) => builder.initial(),
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        match self {
            Self::Admit(builder) => builder.build(server_now, locked).await,
            Self::Stall(_) => {
                let cut = TransientCause::Moved { scopes: Vec::new() };
                Err(RuleError::Store(StoreFault::Transient(cut)))
            }
        }
    }
}

// The owner's delete of one of his trees, named by the born its row holds.
async fn kill(stores: &InPostgres, engine: &Engine<'_>, owner: &str, tree: TreeId) {
    let binding = RoadmapBinding::new().unwrap();
    let codec = binding.codec();
    let store = PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    );
    let owner = EngineAccount::new(owner).unwrap();
    let tree_type = codec.type_decl(RoadmapType::Tree).id();
    let mut read = store.read().await.unwrap();
    let rows = read.find_rows(&codec.account_scope(&owner), tree_type).await.unwrap();
    drop(read);

    let id = tree.text();
    let row = rows.iter().find(|row| row.id().to_json().as_str() == Some(id.as_str())).unwrap();
    let born = Canonical::new(&row.record().lattices().born().unwrap().to_json());
    let death = format!(
        r#"{{"scope": "self/roadmap", "d": [{{"t": "tree", "id": "{id}", "born": {}, "life": ["dead", null]}}]}}"#,
        born.as_str()
    );
    admit_as(
        engine,
        owner.as_str(),
        &Json::parse(death.as_bytes()).unwrap(),
    )
    .await;
}

// One intent admitted as the account's own call, which nothing refuses.
async fn admit_as(engine: &Engine<'_>, account: &str, intent: &Json) {
    let account = EngineAccount::new(account).unwrap();
    let args = Json::parse(b"{}").unwrap();
    let admits = InOrder::new(FixedIntent::new(intent));

    let admitted = engine.engine().call(&account, None, "write", &args, &admits).await.unwrap();
    assert!(!admitted.is_refused(), "{admitted:?}");
}

// Ann's roadmap t_…1 of steps a, b, c and a dead e; t_…2 hangs from c with step d, t_…3 from d with step f.
fn anns_roadmap(reach: &str, kinds: &[&str]) -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let lived = |life: &str| {
        format!(
            r#""life": ["{life}", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
        )
    };
    let step = |id: &str, label: &str, ord: &str, life: &str| {
        format!(
            r#"{{"t": "node", "id": "{id}", {}, "f": {{"label": ["{label}", "{stamp}"], "ord": ["{ord}", "{stamp}"]}}}}"#,
            lived(life)
        )
    };
    let kinds: Vec<String> = kinds
        .iter()
        .enumerate()
        .map(|(ord, kind)| {
            format!(r#"{{"t": "kind", "id": "{kind}", {}, "f": {{"hue": ["olive", "{stamp}"], "label": ["{kind}", "{stamp}"], "ord": ["a{ord}", "{stamp}"]}}}}"#, lived("alive"))
        })
        .collect();
    let head = |tree: &str, nodes: usize| {
        format!(
            r#""tree:{tree}": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1,
                "counters": {{"node": {nodes}, "edge": {}, "kind": {}}}, "digest": "{zeros}",
                "governedBy": "acct:A/roadmap#tree#{tree}"}}"#,
            usize::from(nodes > 1),
            if nodes > 1 { kinds.len() } else { 0 }
        )
    };
    let subtree = |title: &str, parent: &str, holder: &str, depth: usize| {
        format!(
            r#"{{"t": "meta", "id": "meta", "f": {{"title": ["{title}", "{stamp}"], "reach": ["{reach}", "{stamp}"],
                "root": ["t_0000000000000001", "{stamp}"], "depth": [{depth}, "{stamp}"],
                "parent": [{{"tree": "{parent}", "step": "{holder}"}}, "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}}"#
        )
    };
    let alive = lived("alive");

    let state = format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}},
            "accounts": {{"A": {{"name": "Ann"}}, "B": {{"name": "Bob"}}}},
            "scopes": {{
                "acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "{zeros}"}},
                {}, {}, {}}},
            "rows": {{
                "acct:A/roadmap": [
                    {{"t": "tree", "id": "t_0000000000000001", {alive}}},
                    {{"t": "tree", "id": "t_0000000000000002", {alive},
                      "f": {{"parent": [{{"tree": "t_0000000000000001", "step": "c"}}, "{stamp}"]}}}},
                    {{"t": "tree", "id": "t_0000000000000003", {alive},
                      "f": {{"parent": [{{"tree": "t_0000000000000002", "step": "d"}}, "{stamp}"]}}}}],
                "tree:t_0000000000000001": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Reading", "{stamp}"], "visibility": ["{reach}", "{stamp}"],
                      "reach": ["{reach}", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}},
                    {}, {}, {}, {},
                    {{"t": "edge", "id": ["a", "b"], "life": ["alive", "{stamp}"], "seq": 1, "rc": 100, "ru": 100}}{}],
                "tree:t_0000000000000002": [{}, {}],
                "tree:t_0000000000000003": [{}, {}]}}}}"#,
        head("t_0000000000000001", 3),
        head("t_0000000000000002", 1),
        head("t_0000000000000003", 1),
        step("a", "Big task", "a0", "alive"),
        step("b", "Small task", "a1", "alive"),
        step("c", "Inner task", "a2", "alive"),
        step("e", "Gone task", "a3", "dead"),
        kinds.iter().map(|kind| format!(", {kind}")).collect::<String>(),
        subtree("Inner", "t_0000000000000001", "c", 1),
        step("d", "Deep task", "a0", "alive"),
        subtree("Deepest", "t_0000000000000002", "d", 2),
        step("f", "Deepest task", "a0", "alive"),
    );
    Json::parse(state.as_bytes()).unwrap()
}

// Ann's public roadmap t_…1 of `steps` steps, each described by `chars` characters.
fn anns_long_roadmap(steps: usize, chars: usize) -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let alive = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );
    let description = "d".repeat(chars);
    let nodes: Vec<String> = (0..steps)
        .map(|step| {
            format!(
                r#"{{"t": "node", "id": "s{step}", {alive}, "f": {{"label": ["Task {step}", "{stamp}"], "description": ["{description}", "{stamp}"]}}}}"#
            )
        })
        .collect();

    let state = format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}},
            "accounts": {{"A": {{"name": "Ann"}}, "B": {{"name": "Bob"}}}},
            "scopes": {{
                "acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "{zeros}"}},
                "tree:t_0000000000000001": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1,
                    "counters": {{"node": {steps}}}, "digest": "{zeros}",
                    "governedBy": "acct:A/roadmap#tree#t_0000000000000001"}}}},
            "rows": {{
                "acct:A/roadmap": [{{"t": "tree", "id": "t_0000000000000001", {alive}}}],
                "tree:t_0000000000000001": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Long", "{stamp}"], "visibility": ["public", "{stamp}"],
                      "reach": ["public", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}},
                    {}]}}}}"#,
        nodes.join(", "),
    );
    Json::parse(state.as_bytes()).unwrap()
}

async fn engine<'c>(stores: &'c InPostgres, state: &Json) -> Engine<'c> {
    let binding = ProjectedAdmission.binding().unwrap();
    let now = EpochMs::new(10_000).unwrap();
    CorpusEngine::new(stores, state, binding, now).await.unwrap()
}

fn calls<'e, 'c>(engine: &'e Engine<'c>) -> EngineCalls<'e, 'c> {
    let binding = RoadmapBinding::new().unwrap();
    EngineCalls {
        engine,
        codec: Arc::clone(binding.codec()),
    }
}

fn fork_tree<C: ServerCalls>(stores: &InPostgres, calls: C) -> ForkTree<PgStore, C> {
    let binding = RoadmapBinding::new().unwrap();
    let store = Arc::new(PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(2),
        Arc::clone(binding.registry()),
    ));
    ForkTree::new(store, calls, Arc::clone(binding.codec()))
}

// Bob's standing roadmaps, each by its title and present steps, from one read of the store.
async fn bobs_roadmaps(stores: &InPostgres) -> Vec<(String, String, usize)> {
    let binding = RoadmapBinding::new().unwrap();
    let store = PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    );
    let mut read = store.read().await.unwrap();
    let bob = EngineAccount::new("B").unwrap();
    let stored = StoredAccount::find(binding.codec(), &mut read, &bob, AccountRead::Roadmaps);
    let account = stored.await.unwrap().into_account();

    let mut roadmaps: Vec<(String, String, usize)> = account
        .roadmaps()
        .into_iter()
        .filter(|roadmap| account.standing(roadmap.tree()).stands())
        .map(|roadmap| {
            let title = account.title(roadmap.tree()).unwrap_or_default().to_owned();
            (roadmap.tree().text(), title, roadmap.present_steps())
        })
        .collect();
    roadmaps.sort();
    roadmaps
}

// Every alive tree row of Bob's account, standing or not.
async fn bobs_trees(stores: &InPostgres) -> Vec<String> {
    let binding = RoadmapBinding::new().unwrap();
    let store = PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    );
    let bob = EngineAccount::new("B").unwrap();
    let tree_type = binding.codec().type_decl(RoadmapType::Tree).id();
    let mut read = store.read().await.unwrap();
    let rows = read.find_rows(&binding.codec().account_scope(&bob), tree_type).await.unwrap();

    let alive = rows.iter().filter(|row| row.record().is_alive());
    let mut trees: Vec<String> =
        alive.map(|row| row.id().to_json().as_str().unwrap().to_owned()).collect();
    trees.sort();
    trees
}

// What each stored part of Bob's request wrote: `opening`, or the stage its detail names.
async fn stages(tables: &PgPool, request: &str) -> Vec<String> {
    let query = "select parts from sync.requests where account = 'B' and request_id = $1";
    let parts: String = sqlx::query_scalar(query).bind(request).fetch_one(tables).await.unwrap();
    let parts = Json::parse(parts.as_bytes()).unwrap();

    let written = parts.as_array().unwrap().iter().map(|part| {
        let detail = part.get("result").and_then(|result| result.get("detail")).unwrap();
        match detail.get("stage") {
            Some(stage) => Canonical::new(stage).as_str().to_owned(),
            None => "opening".to_owned(),
        }
    });
    written.collect()
}

fn tree(id: &str) -> TreeId {
    TreeId::new(id).unwrap()
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_copies_the_branch_stage_by_stage_in_the_cpp_order_and_its_request_answers_the_receipt_even_once_the_copy_died()
 {
    with_postgres(
        "fork_copies_the_branch",
        async |stores, tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
            let forks = fork_tree(stores, calls(&engine));
            let bob = AccountId::new("B");
            let request = RequestId::new("req-1").unwrap();
            let source = tree("t_0000000000000001");
            let fork = ForkRequest::new(source);
            let seed = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]));
            let root = seed.copy(source);
            let inner = seed.copy(tree("t_0000000000000002"));
            let deepest = seed.copy(tree("t_0000000000000003"));

            let forked = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([0; 16]),
                    &fork,
                )
                .await;
            let copied = bobs_roadmaps(stores).await;
            let written = stages(tables, "req-1").await;

            let again = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([1; 16]),
                    &fork,
                )
                .await;

            kill(stores, &engine, "B", root).await;
            let after_death = bobs_roadmaps(stores).await;
            let resent = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([2; 16]),
                    &fork,
                )
                .await;

            let expected = Forked::new(
                root,
                BTreeMap::from([
                    (source, root),
                    (tree("t_0000000000000002"), inner),
                    (tree("t_0000000000000003"), deepest),
                ]),
            );
            assert_eq!(forked.unwrap(), expected);
            let mut standing = vec![
                (root.text(), "Reading".to_owned(), 3),
                (inner.text(), "Inner task".to_owned(), 1),
                (deepest.text(), "Deep task".to_owned(), 1),
            ];
            standing.sort();
            assert_eq!(copied, standing);
            let stage = |name: &str, copy: TreeId| format!(r#"{{"{name}":"{}"}}"#, copy.text());
            assert_eq!(
                written,
                [
                    "opening".to_owned(),
                    stage("content", root),
                    stage("content", inner),
                    stage("content", deepest),
                    stage("meta", deepest),
                    stage("meta", inner),
                    stage("meta", root),
                ]
            );
            assert_eq!(
                [again.unwrap(), resent.unwrap()],
                [expected.clone(), expected]
            );
            assert_eq!(after_death, Vec::<(String, String, usize)>::new());
        },
    )
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_is_refused_before_it_writes_a_copy_id_held_a_grant_missing_a_subtree_a_private_source_and_a_copy_past_a_cap()
 {
    with_postgres("fork_refusals", async |stores, _tables, _options| {
        let bob = AccountId::new("B");
        let entropy = || Entropy::new([0; 16]);
        let source = tree("t_0000000000000001");
        let request = RequestId::new("req-9").unwrap();
        let held_copy = IdSeed::new(&bob, Some(&request), entropy()).copy(tree("t_0000000000000002"));

        let public = engine(stores, &anns_roadmap("public", &["build"])).await;
        let planted = format!(
            r#"{{"scope": "self/roadmap", "d": [{{"t": "tree", "id": "{}", "born": null, "life": ["alive", null]}}]}}"#,
            held_copy.text()
        );
        admit_as(&public, "B", &Json::parse(planted.as_bytes()).unwrap()).await;

        let forks = fork_tree(stores, calls(&public));
        let root = ForkRequest::new(source);
        let foreign = ForkRequest::new(source).with_id(tree("t_0000000000000002"));
        let subtree = ForkRequest::new(tree("t_0000000000000002"));
        let foreign_id = forks.run(&bob, &[Grant::Write], None, entropy(), &foreign).await;
        let held_id = forks.run(&bob, &[Grant::Write], Some(&request), entropy(), &root).await;
        let ungranted = forks.run(&bob, &[Grant::Read], None, entropy(), &root).await;
        let not_a_root = forks.run(&bob, &[Grant::Write], None, entropy(), &subtree).await;
        let held_trees = bobs_trees(stores).await;
        drop(forks);
        drop(public);

        let private = engine(stores, &anns_roadmap("private", &["build"])).await;
        let unread = fork_tree(stores, calls(&private)).run(&bob, &[Grant::Write], None, entropy(), &root).await;
        drop(private);

        let seven = ["k1", "k2", "k3", "k4", "k5", "k6", "k7"];
        let crowded = engine(stores, &anns_roadmap("public", &seven)).await;
        let capped = fork_tree(stores, calls(&crowded)).run(&bob, &[Grant::Write], None, entropy(), &root).await;
        let trees = bobs_trees(stores).await;

        let refused = [foreign_id, held_id, ungranted, not_a_root, unread, capped].map(|refused| match refused {
            Err(ForkFailure::Refused(CallRefusal::Own(refusal))) => refusal,
            other => panic!("not refused: {other:?}"),
        });
        assert_eq!(
            refused,
            [
                ForkError::TreeIdTaken {
                    tree: tree("t_0000000000000002")
                },
                ForkError::TreeIdTaken { tree: held_copy },
                ForkError::NotGranted,
                ForkError::NotARoot {
                    tree: tree("t_0000000000000002"),
                    place: Parent::new(source, StepId::new("c").unwrap()),
                    root: source
                },
                ForkError::NoSuchTree { tree: source },
                ForkError::OverCapacity {
                    source,
                    capacity: Capacity::Kinds,
                    count: 7,
                    max: 6
                },
            ]
        );
        assert_eq!(held_trees, [held_copy.text()]);
        assert_eq!(trees, Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_whose_subtree_dies_between_its_read_and_its_lock_reads_again_and_copies_what_stands()
 {
    with_postgres("fork_races_a_death", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let death = r#"{"scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000002",
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", null]}]}"#;
        let racing = RacingCalls {
            calls: calls(&engine),
            race: Json::parse(death.as_bytes()).unwrap(),
            raced: AtomicBool::new(false),
        };
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);

        let forks = fork_tree(stores, racing);
        let fork = ForkRequest::new(source);
        let forked = forks
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([0; 16]),
                &fork,
            )
            .await;
        let trees = bobs_trees(stores).await;
        let copied = bobs_roadmaps(stores).await;

        assert_eq!(
            forked.unwrap(),
            Forked::new(root, BTreeMap::from([(source, root)]))
        );
        assert_eq!(trees, [root.text()]);
        assert_eq!(copied, [(root.text(), "Reading".to_owned(), 3)]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_whose_source_is_renamed_between_its_read_and_its_lock_copies_the_new_title() {
    with_postgres("fork_races_a_rename", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let rename = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Renamed reading", null]}}]}"#;
        let racing = RacingCalls {
            calls: calls(&engine),
            race: Json::parse(rename.as_bytes()).unwrap(),
            raced: AtomicBool::new(false),
        };
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);

        let forks = fork_tree(stores, racing);
        let fork = ForkRequest::new(source);
        let forked = forks
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([0; 16]),
                &fork,
            )
            .await;
        let copied = bobs_roadmaps(stores).await;

        let inner = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]))
            .copy(tree("t_0000000000000002"));
        let deepest = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]))
            .copy(tree("t_0000000000000003"));
        let mut standing = vec![
            (root.text(), "Renamed reading".to_owned(), 3),
            (inner.text(), "Inner task".to_owned(), 1),
            (deepest.text(), "Deep task".to_owned(), 1),
        ];
        standing.sort();
        assert_eq!(forked.unwrap().tree(), root);
        assert_eq!(copied, standing);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_cut_short_goes_on_from_its_stored_parts_and_kills_the_copy_whose_source_died_since()
{
    with_postgres("fork_resumes", async |stores, tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let stalling = StallingCalls {
            calls: calls(&engine),
            killed: tree("t_0000000000000003"),
            stalled: AtomicBool::new(false),
        };
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let seed = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]));
        let root = seed.copy(source);
        let inner = seed.copy(tree("t_0000000000000002"));
        let deepest = seed.copy(tree("t_0000000000000003"));

        let forks = fork_tree(stores, stalling);
        let fork = ForkRequest::new(source);
        let forked = forks
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([0; 16]),
                &fork,
            )
            .await;
        let trees = bobs_trees(stores).await;
        let copied = bobs_roadmaps(stores).await;
        let written = stages(tables, "req-1").await;

        let expected = Forked::new(
            root,
            BTreeMap::from([
                (source, root),
                (tree("t_0000000000000002"), inner),
                (tree("t_0000000000000003"), deepest),
            ]),
        );
        assert_eq!(forked.unwrap(), expected);
        let mut alive = vec![root.text(), inner.text()];
        alive.sort();
        assert_eq!(trees, alive);
        let mut standing = vec![
            (root.text(), "Reading".to_owned(), 3),
            (inner.text(), "Inner task".to_owned(), 1),
        ];
        standing.sort();
        assert_eq!(copied, standing);
        let stage = |name: &str, copy: TreeId| format!(r#"{{"{name}":"{}"}}"#, copy.text());
        assert_eq!(
            written,
            [
                "opening".to_owned(),
                stage("content", root),
                stage("content", inner),
                stage("meta", inner),
                format!(r#"{{"deaths":["{}"]}}"#, deepest.text()),
                stage("meta", root),
            ]
        );
    })
    .await;
}

// Bob's fork of Ann's long roadmap: its receipt, his standing roadmaps and how many admits the call took.
async fn long_fork(
    stores: &InPostgres,
    tables: &PgPool,
    steps: usize,
    chars: usize,
) -> (Forked, Vec<(String, String, usize)>, usize) {
    let engine = engine(stores, &anns_long_roadmap(steps, chars)).await;
    let bob = AccountId::new("B");
    let request = RequestId::new("req-1").unwrap();

    let forks = fork_tree(stores, calls(&engine));
    let fork = ForkRequest::new(tree("t_0000000000000001"));
    let forked = forks
        .run(
            &bob,
            &[Grant::Write],
            Some(&request),
            Entropy::new([0; 16]),
            &fork,
        )
        .await;
    let copied = bobs_roadmaps(stores).await;
    let admits = stages(tables, "req-1").await.len();

    (forked.unwrap(), copied, admits)
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_past_what_one_push_holds_lands_whole_an_intent_of_at_most_a_push_at_a_time() {
    with_postgres("fork_past_a_push", async |stores, tables, _options| {
        let source = tree("t_0000000000000001");
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);

        let (forked, copied, admits) = long_fork(stores, tables, 600, 8_000).await;

        assert_eq!(forked, Forked::new(root, BTreeMap::from([(source, root)])));
        assert_eq!(copied, [(root.text(), "Long".to_owned(), 600)]);
        assert_eq!(admits, 5);
    })
    .await;
}

// The legal maximum takes 80 admits and about three minutes in a debug build, so the suite runs it on demand.
#[tokio::test]
#[ignore = "measures a fork of 10,000 steps of 16,000-character descriptions: run by hand with ROADMAP_TEST_DATABASE_URL"]
async fn a_fork_at_the_legal_maximum_of_steps_and_description_lands_whole() {
    with_postgres("fork_at_the_maximum", async |stores, tables, _options| {
        let source = tree("t_0000000000000001");
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);

        let (forked, copied, admits) = long_fork(stores, tables, 10_000, 16_000).await;

        assert_eq!(forked, Forked::new(root, BTreeMap::from([(source, root)])));
        assert_eq!(copied, [(root.text(), "Long".to_owned(), 10_000)]);
        assert_eq!(admits, 80);
    })
    .await;
}
