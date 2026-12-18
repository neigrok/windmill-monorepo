use std::any::Any;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use actions::calls::ServerCalls;
use actions::errors::{CallFailure, ForkFailure};
use actions::fork_tree::ForkTree;
use binding::binding::{RoadmapBinding, RoadmapElsewhere, RoadmapProjection};
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::calls::fork::ForkCall;
use binding::codec::{RecordCodec, RoadmapType};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::errors::CallRefusal;
use binding::rules::RoadmapRules;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::errors::{Capacity, CopyId, ForkError};
use domain::ids::{AccountId, Entropy, IdSeed, RequestId, StepId, TreeId, TreeSeq};
use domain::plans::fork::{ForkRequest, Forked, SourceHeads};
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
use sync_core::id::{AccountId as EngineAccount, ScopeKey};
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

// Admits Ann's intents before the first call, as her writes would land between the fork's read and its lock.
struct RacedCalls<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    race: Vec<Json>,
    raced: AtomicBool,
}

impl ServerCalls for RacedCalls<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        if !self.raced.swap(true, Ordering::SeqCst) {
            for intent in &self.race {
                admit_as(self.calls.engine, "A", intent).await;
            }
        }

        self.calls.call(caller, request, call).await
    }
}

// Cuts each call short at its admit `cut_at`, as a crash would: the row runs on until its lease lapses.
struct CutCalls<'e, 'c> {
    calls: EngineCalls<'e, 'c>,
    cut_at: usize,
}

impl ServerCalls for CutCalls<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        let caller = EngineAccount::new(caller.as_str()).unwrap();
        let admits = CutAdmits {
            admits: BuiltAdmits::new(&self.calls.codec, &*call),
            cut_at: self.cut_at,
        };
        let request = request.map(RequestId::as_str);
        let args = call.args();

        let called = self.calls.engine.engine().call(&caller, request, call.tool(), &args, &admits);
        let admitted = called.await.map_err(CallFailure::Call)?;
        Ok(admits.admits.answer(&admitted))
    }
}

struct CutAdmits<'c, C> {
    admits: BuiltAdmits<'c, C>,
    cut_at: usize,
}

impl<'c, T, C: BuiltCall> CallAdmits<T> for CutAdmits<'c, C> {
    type Builder = Cut<<BuiltAdmits<'c, C> as CallAdmits<T>>::Builder>;

    fn first(&self) -> Self::Builder {
        Cut::Before(CallAdmits::<T>::first(&self.admits))
    }

    fn next(&self, results: &[Json]) -> Option<Self::Builder> {
        let next = CallAdmits::<T>::next(&self.admits, results)?;
        if results.len() == self.cut_at {
            return Some(Cut::At(next));
        }

        Some(Cut::Before(next))
    }
}

enum Cut<B> {
    Before(B),
    At(B),
}

impl<T, B: IntentBuilder<T>> IntentBuilder<T> for Cut<B> {
    fn initial(&self) -> Initial<'_> {
        match self {
            Self::Before(builder) | Self::At(builder) => builder.initial(),
        }
    }

    async fn build<L: Locked<T>>(
        &self,
        server_now: EpochMs,
        locked: &mut L,
    ) -> Result<Built, RuleError> {
        match self {
            Self::Before(builder) => builder.build(server_now, locked).await,
            Self::At(_) => {
                let cut = TransientCause::Moved { scopes: Vec::new() };
                Err(RuleError::Store(StoreFault::Transient(cut)))
            }
        }
    }
}

// Keeps the first fork call it runs, so a test can wake that send again as a sleeper past its lease (§6.3 step 2).
struct HeldCalls<'e, 'c, 'h> {
    calls: CutCalls<'e, 'c>,
    held: &'h Mutex<Option<Arc<ForkCall>>>,
}

impl ServerCalls for HeldCalls<'_, '_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        let any: Arc<dyn Any + Send + Sync> = call.clone();
        let fork = any.downcast::<ForkCall>().unwrap();
        self.held.lock().unwrap().get_or_insert(fork);

        self.calls.call(caller, request, call).await
    }
}

// The born a stored row holds, in the form a death names it.
async fn born(stores: &InPostgres, scope: &ScopeKey, row_type: RoadmapType, id: &str) -> String {
    let binding = RoadmapBinding::new().unwrap();
    let store = PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    );
    let row_type = binding.codec().type_decl(row_type).id();
    let mut read = store.read().await.unwrap();
    let rows = read.find_rows(scope, row_type).await.unwrap();

    let row = rows.iter().find(|row| row.id().to_json().as_str() == Some(id)).unwrap();
    Canonical::new(&row.record().lattices().born().unwrap().to_json()).as_str().to_owned()
}

// The owner's delete of one of his trees, named by the born its row holds.
async fn kill(stores: &InPostgres, engine: &Engine<'_>, owner: &str, tree: TreeId) {
    let binding = RoadmapBinding::new().unwrap();
    let account = binding.codec().account_scope(&EngineAccount::new(owner).unwrap());
    let born = born(stores, &account, RoadmapType::Tree, &tree.text()).await;

    let death = format!(
        r#"{{"scope": "self/roadmap", "d": [{{"t": "tree", "id": "{}", "born": {born}, "life": ["dead", null]}}]}}"#,
        tree.text()
    );
    admit_as(engine, owner, &json(&death)).await;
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

// Ann's roadmap with a dead step x of t_…1 that holds her subtree t_…4, hidden until x comes back.
fn anns_roadmap_with_hidden_subtree() -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let lived = |life: &str| {
        format!(r#""life":["{life}","{stamp}"],"born":"{stamp}","seq":1,"rc":100,"ru":100"#)
    };
    let base = Canonical::new(&anns_roadmap("public", &["build"])).as_str().to_owned();

    let tree_row = format!(
        r#"{{"t":"tree","id":"t_0000000000000004",{},"f":{{"parent":[{{"tree":"t_0000000000000001","step":"x"}},"{stamp}"]}}}},"#,
        lived("alive")
    );
    let holder = format!(
        r#"{{"t":"node","id":"x",{},"f":{{"label":["Hidden holder","{stamp}"],"ord":["a4","{stamp}"]}}}},"#,
        lived("dead")
    );
    let scope = format!(
        r#""tree:t_0000000000000004":{{"kind":"tree","owner":"A","state":"alive","seq":1,"counters":{{"node":1}},"digest":"{zeros}","governedBy":"acct:A/roadmap#tree#t_0000000000000004"}},"#
    );
    let rows = format!(
        r#""tree:t_0000000000000004":[{{"t":"meta","id":"meta","f":{{"title":["Revived","{stamp}"],"reach":["public","{stamp}"],"root":["t_0000000000000001","{stamp}"],"depth":[1,"{stamp}"],"parent":[{{"tree":"t_0000000000000001","step":"x"}},"{stamp}"]}},"seq":1,"rc":100,"ru":100}},{{"t":"node","id":"g",{},"f":{{"label":["Revived task","{stamp}"],"ord":["a0","{stamp}"]}}}}],"#,
        lived("alive")
    );

    let hidden = base
        .replacen(
            r#""rows":{"acct:A/roadmap":["#,
            &format!(r#""rows":{{{rows}"acct:A/roadmap":[{tree_row}"#),
            1,
        )
        .replacen(r#""scopes":{"#, &format!(r#""scopes":{{{scope}"#), 1)
        .replacen(
            r#""tree:t_0000000000000001":["#,
            &format!(r#""tree:t_0000000000000001":[{holder}"#),
            1,
        );
    json(&hidden)
}

// Ann's roadmap whose step a points, in her overlay of t_…1, at her roadmap t_…2.
fn anns_roadmap_with_a_pointer() -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let base = Canonical::new(&anns_roadmap("public", &["build"])).as_str().to_owned();

    let scope = format!(
        r#""acct:A/overlay/t_0000000000000001":{{"kind":"overlay","owner":"A","state":"alive","seq":1,"counters":{{}},"digest":"{zeros}","governedBy":"tree:t_0000000000000001"}},"#
    );
    let rows = format!(
        r#""acct:A/overlay/t_0000000000000001":[{{"t":"pointer","id":"a","life":["alive","{stamp}"],"seq":1,"rc":100,"ru":100,"f":{{"opens":["t_0000000000000002","{stamp}"]}}}}],"#
    );

    let pointed = base.replacen(r#""rows":{"#, &format!(r#""rows":{{{rows}"#), 1).replacen(
        r#""scopes":{"#,
        &format!(r#""scopes":{{{scope}"#),
        1,
    );
    json(&pointed)
}

// Ann's public roadmap t_…1 of `steps` steps, each described by `chars` characters, and of `kinds`.
fn anns_long_roadmap(steps: usize, chars: usize, kinds: &[&str]) -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let alive = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );
    let description = "d".repeat(chars);
    let nodes = (0..steps).map(|step| {
        format!(
            r#", {{"t": "node", "id": "s{step}", {alive}, "f": {{"label": ["Task {step}", "{stamp}"], "description": ["{description}", "{stamp}"]}}}}"#
        )
    });
    let kinds_rows = kinds.iter().enumerate().map(|(ord, kind)| {
        format!(
            r#", {{"t": "kind", "id": "{kind}", {alive}, "f": {{"hue": ["olive", "{stamp}"], "label": ["{kind}", "{stamp}"], "ord": ["a{ord}", "{stamp}"]}}}}"#
        )
    });

    let state = format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}},
            "accounts": {{"A": {{"name": "Ann"}}, "B": {{"name": "Bob"}}}},
            "scopes": {{
                "acct:A/roadmap": {{"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "{zeros}"}},
                "tree:t_0000000000000001": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1,
                    "counters": {{"node": {steps}, "kind": {}}}, "digest": "{zeros}",
                    "governedBy": "acct:A/roadmap#tree#t_0000000000000001"}}}},
            "rows": {{
                "acct:A/roadmap": [{{"t": "tree", "id": "t_0000000000000001", {alive}}}],
                "tree:t_0000000000000001": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Long", "{stamp}"], "visibility": ["public", "{stamp}"],
                      "reach": ["public", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}}
                    {}{}]}}}}"#,
        kinds.len(),
        kinds_rows.collect::<String>(),
        nodes.collect::<String>(),
    );
    json(&state)
}

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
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

// What a fork answered: its receipt or its refusal; no other failure is expected.
fn answered(forked: Result<Forked, ForkFailure>) -> Result<Forked, CallRefusal<ForkError>> {
    match forked {
        Ok(forked) => Ok(forked),
        Err(ForkFailure::Refused(refusal)) => Err(refusal),
        Err(other) => panic!("neither answered nor refused: {other:?}"),
    }
}

// One of Bob's standing roadmaps: its tree, title and present steps.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Copied {
    tree: String,
    title: String,
    steps: usize,
}

impl Copied {
    fn new(tree: TreeId, title: &str, steps: usize) -> Self {
        Self {
            tree: tree.text(),
            title: title.to_owned(),
            steps,
        }
    }
}

// Bob's standing roadmaps from one read of the store.
async fn bobs_roadmaps(stores: &InPostgres) -> Vec<Copied> {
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

    let mut roadmaps: Vec<Copied> = account
        .roadmaps()
        .into_iter()
        .filter(|roadmap| account.standing(roadmap.tree()).stands())
        .map(|roadmap| {
            let title = account.title(roadmap.tree()).unwrap_or_default();
            Copied::new(roadmap.tree(), title, roadmap.present_steps())
        })
        .collect();
    roadmaps.sort();
    roadmaps
}

// Every alive tree row of the account, standing or not.
async fn alive_trees(stores: &InPostgres, account: &str) -> Vec<String> {
    let binding = RoadmapBinding::new().unwrap();
    let store = PgStore::new(
        stores.relay().options().clone(),
        PgPoolOptions::new().max_connections(1),
        Arc::clone(binding.registry()),
    );
    let account = EngineAccount::new(account).unwrap();
    let tree_type = binding.codec().type_decl(RoadmapType::Tree).id();
    let mut read = store.read().await.unwrap();
    let rows = read.find_rows(&binding.codec().account_scope(&account), tree_type).await.unwrap();

    let alive = rows.iter().filter(|row| row.record().is_alive());
    let mut trees: Vec<String> =
        alive.map(|row| row.id().to_json().as_str().unwrap().to_owned()).collect();
    trees.sort();
    trees
}

// What each stored part of the account's request holds: `opening`, the stage its detail names, or the code refused.
async fn stages(tables: &PgPool, account: &str, request: &str) -> Vec<String> {
    let query = "select parts from sync.requests where account = $1 and request_id = $2";
    let parts: String =
        sqlx::query_scalar(query).bind(account).bind(request).fetch_one(tables).await.unwrap();
    let parts = json(&parts);

    let written = parts.as_array().unwrap().iter().map(|part| {
        let result = part.get("result").unwrap();
        if let Some(code) = result.get("code") {
            return format!("refused {}", Canonical::new(code).as_str());
        }

        match result.get("detail").unwrap().get("stage") {
            Some(stage) => Canonical::new(stage).as_str().to_owned(),
            None => "opening".to_owned(),
        }
    });
    written.collect()
}

fn tree(id: &str) -> TreeId {
    TreeId::new(id).unwrap()
}

// The heads a reader's fork keeps in its receipt: its trees' alone, since it copies no pointers.
fn reader_heads(trees: BTreeMap<TreeId, TreeSeq>) -> SourceHeads {
    SourceHeads::new(trees, BTreeMap::new())
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_copies_the_branch_stage_by_stage_in_the_cpp_order_and_its_request_answers_the_receipt_even_once_the_copy_and_its_source_died()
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
            let written = stages(tables, "B", "req-1").await;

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
            kill(stores, &engine, "A", source).await;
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
                reader_heads(BTreeMap::from([
                    (source, TreeSeq::new(1)),
                    (tree("t_0000000000000002"), TreeSeq::new(1)),
                    (tree("t_0000000000000003"), TreeSeq::new(1)),
                ])),
            );
            assert_eq!(forked.unwrap(), expected);
            let mut standing = vec![
                Copied::new(root, "Reading", 3),
                Copied::new(inner, "Inner task", 1),
                Copied::new(deepest, "Deep task", 1),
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
            assert_eq!(after_death, []);
        },
    )
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_is_refused_before_it_writes_a_copy_id_held_alive_or_dead_a_grant_missing_a_subtree_a_private_source_and_a_copy_past_a_cap()
 {
    with_postgres("fork_refusals", async |stores, _tables, _options| {
        let bob = AccountId::new("B");
        let entropy = || Entropy::new([0; 16]);
        let source = tree("t_0000000000000001");
        let subtree_request = RequestId::new("req-9").unwrap();
        let root_request = RequestId::new("req-8").unwrap();
        let held_copy = IdSeed::new(&bob, Some(&subtree_request), entropy()).copy(tree("t_0000000000000002"));
        let dead_copy = IdSeed::new(&bob, Some(&root_request), entropy()).copy(source);

        let public = engine(stores, &anns_roadmap("public", &["build"])).await;
        let plant = |copy: TreeId| {
            json(&format!(
                r#"{{"scope": "self/roadmap", "d": [{{"t": "tree", "id": "{}", "born": null, "life": ["alive", null]}}]}}"#,
                copy.text()
            ))
        };
        admit_as(&public, "B", &plant(held_copy)).await;
        admit_as(&public, "B", &plant(dead_copy)).await;
        kill(stores, &public, "B", dead_copy).await;

        let forks = fork_tree(stores, calls(&public));
        let root = ForkRequest::new(source);
        let foreign = ForkRequest::new(source).with_id(tree("t_0000000000000002"));
        let subtree = ForkRequest::new(tree("t_0000000000000002"));
        let foreign_id = forks.run(&bob, &[Grant::Write], None, entropy(), &foreign).await;
        let held_id = forks.run(&bob, &[Grant::Write], Some(&subtree_request), entropy(), &root).await;
        let dead_id = forks.run(&bob, &[Grant::Write], Some(&root_request), entropy(), &root).await;
        let ungranted = forks.run(&bob, &[Grant::Read], None, entropy(), &root).await;
        let not_a_root = forks.run(&bob, &[Grant::Write], None, entropy(), &subtree).await;
        let held_trees = alive_trees(stores, "B").await;
        drop(forks);
        drop(public);

        let private = engine(stores, &anns_roadmap("private", &["build"])).await;
        let unread = fork_tree(stores, calls(&private)).run(&bob, &[Grant::Write], None, entropy(), &root).await;
        drop(private);

        let seven = ["k1", "k2", "k3", "k4", "k5", "k6", "k7"];
        let crowded = engine(stores, &anns_roadmap("public", &seven)).await;
        let capped = fork_tree(stores, calls(&crowded)).run(&bob, &[Grant::Write], None, entropy(), &root).await;
        let trees = alive_trees(stores, "B").await;

        let refused = [foreign_id, held_id, dead_id, ungranted, not_a_root, unread, capped].map(answered);
        assert_eq!(
            refused,
            [
                ForkError::TreeIdTaken {
                    tree: tree("t_0000000000000002"),
                    id: CopyId::Asked
                },
                ForkError::TreeIdTaken {
                    tree: held_copy,
                    id: CopyId::Derived
                },
                ForkError::TreeIdTaken {
                    tree: dead_copy,
                    id: CopyId::Derived
                },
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
            .map(|refusal| Err(CallRefusal::Own(refusal)))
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
        let raced = RacedCalls {
            calls: calls(&engine),
            race: vec![json(death)],
            raced: AtomicBool::new(false),
        };
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);

        let forks = fork_tree(stores, raced);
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
        let trees = alive_trees(stores, "B").await;
        let copied = bobs_roadmaps(stores).await;

        let expected = Forked::new(
            root,
            BTreeMap::from([(source, root)]),
            reader_heads(BTreeMap::from([(source, TreeSeq::new(1))])),
        );
        assert_eq!(forked.unwrap(), expected);
        assert_eq!(trees, [root.text()]);
        assert_eq!(copied, [Copied::new(root, "Reading", 3)]);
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
        let raced = RacedCalls {
            calls: calls(&engine),
            race: vec![json(rename)],
            raced: AtomicBool::new(false),
        };
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let seed = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]));
        let root = seed.copy(source);
        let inner = seed.copy(tree("t_0000000000000002"));
        let deepest = seed.copy(tree("t_0000000000000003"));

        let forks = fork_tree(stores, raced);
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

        let expected = Forked::new(
            root,
            BTreeMap::from([
                (source, root),
                (tree("t_0000000000000002"), inner),
                (tree("t_0000000000000003"), deepest),
            ]),
            reader_heads(BTreeMap::from([
                (source, TreeSeq::new(2)),
                (tree("t_0000000000000002"), TreeSeq::new(1)),
                (tree("t_0000000000000003"), TreeSeq::new(1)),
            ])),
        );
        assert_eq!(forked.unwrap(), expected);
        let mut standing = vec![
            Copied::new(root, "Renamed reading", 3),
            Copied::new(inner, "Inner task", 1),
            Copied::new(deepest, "Deep task", 1),
        ];
        standing.sort();
        assert_eq!(copied, standing);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_whose_root_turns_private_at_its_lock_stores_nothing_and_forks_once_the_root_is_public_again()
 {
    with_postgres(
        "fork_races_a_private_root",
        async |stores, _tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
            let private = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"reach": ["private", null], "visibility": ["private", null]}}]}"#;
            let raced = RacedCalls {
                calls: calls(&engine),
                race: vec![json(private)],
                raced: AtomicBool::new(false),
            };
            let bob = AccountId::new("B");
            let request = RequestId::new("signup-t_0000000000000001").unwrap();
            let source = tree("t_0000000000000001");
            let seed = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]));
            let root = seed.copy(source);
            let inner = seed.copy(tree("t_0000000000000002"));
            let deepest = seed.copy(tree("t_0000000000000003"));

            let forks = fork_tree(stores, raced);
            let fork = ForkRequest::new(source);
            let unread = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([0; 16]),
                    &fork,
                )
                .await;
            let trees = alive_trees(stores, "B").await;

            let public = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"reach": ["public", null], "visibility": ["public", null]}}]}"#;
            admit_as(&engine, "A", &json(public)).await;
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

            assert_eq!(
                answered(unread),
                Err(CallRefusal::Own(ForkError::NoSuchTree { tree: source }))
            );
            assert_eq!(trees, Vec::<String>::new());
            let expected = Forked::new(
                root,
                BTreeMap::from([
                    (source, root),
                    (tree("t_0000000000000002"), inner),
                    (tree("t_0000000000000003"), deepest),
                ]),
                reader_heads(BTreeMap::from([
                    (source, TreeSeq::new(3)),
                    (tree("t_0000000000000002"), TreeSeq::new(3)),
                    (tree("t_0000000000000003"), TreeSeq::new(3)),
                ])),
            );
            assert_eq!(answered(forked), Ok(expected));
            let mut standing = vec![
                Copied::new(root, "Reading", 3),
                Copied::new(inner, "Inner task", 1),
                Copied::new(deepest, "Deep task", 1),
            ];
            standing.sort();
            assert_eq!(copied, standing);
        },
    )
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_cut_short_answers_busy_until_its_lease_lapses_then_refuses_a_grantless_resend_and_goes_on_keeping_a_step_its_new_owner_deleted()
 {
    with_postgres("fork_resumes", async |stores, tables, _options| {
        let engine = engine(stores, &anns_long_roadmap(600, 8_000, &[])).await;
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);
        let fork = ForkRequest::new(source);

        let cut = fork_tree(stores, CutCalls { calls: calls(&engine), cut_at: 2 });
        let running = cut.run(&bob, &[Grant::Write], Some(&request), Entropy::new([0; 16]), &fork).await;
        let cut_parts = stages(tables, "B", "req-1").await;

        let codec = Arc::clone(RoadmapBinding::new().unwrap().codec());
        let born = born(stores, &codec.tree_scope(root), RoadmapType::Node, "s0").await;
        let death = format!(
            r#"{{"scope": "tree/{}", "d": [{{"t": "node", "id": "s0", "born": {born}, "life": ["dead", null]}}]}}"#,
            root.text()
        );
        admit_as(&engine, "B", &json(&death)).await;
        engine.wall().set(EpochMs::new(100_000).unwrap());

        let forks = fork_tree(stores, calls(&engine));
        let grantless = forks.run(&bob, &[], Some(&request), Entropy::new([1; 16]), &fork).await;
        let grantless_parts = stages(tables, "B", "req-1").await;

        let forked = forks.run(&bob, &[Grant::Write], Some(&request), Entropy::new([1; 16]), &fork).await;
        let copied = bobs_roadmaps(stores).await;
        let written = stages(tables, "B", "req-1").await;

        assert_eq!(answered(running), Err(CallRefusal::RequestRunning));
        let content = format!(r#"{{"content":"{}"}}"#, root.text());
        assert_eq!(cut_parts, ["opening".to_owned(), content.clone()]);
        assert_eq!(answered(grantless), Err(CallRefusal::Own(ForkError::NotGranted)));
        assert_eq!(grantless_parts, cut_parts);
        let expected = Forked::new(
            root,
            BTreeMap::from([(source, root)]),
            reader_heads(BTreeMap::from([(source, TreeSeq::new(1))])),
        );
        assert_eq!(answered(forked), Ok(expected));
        assert_eq!(copied, [Copied::new(root, "Long", 599)]);
        assert_eq!(
            written,
            [
                "opening".to_owned(),
                content.clone(),
                content.clone(),
                content.clone(),
                format!(r#"{{"meta":"{}"}}"#, root.text()),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_cut_short_whose_source_moved_since_kills_every_copy_and_answers_source_moved_to_each_resend()
 {
    with_postgres(
        "fork_resumes_a_moved_source",
        async |stores, tables, _options| {
            let six = ["k1", "k2", "k3", "k4", "k5", "k6"];
            let engine = engine(stores, &anns_long_roadmap(600, 8_000, &six)).await;
            let bob = AccountId::new("B");
            let request = RequestId::new("req-1").unwrap();
            let source = tree("t_0000000000000001");
            let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);
            let fork = ForkRequest::new(source);

            let cut = fork_tree(
                stores,
                CutCalls {
                    calls: calls(&engine),
                    cut_at: 2,
                },
            );
            let running = cut
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([0; 16]),
                    &fork,
                )
                .await;

            let swap = r#"{"scope": "tree/t_0000000000000001", "d": [
            {"t": "kind", "id": "k1", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", null]},
            {"t": "kind", "id": "k7", "born": null, "life": ["alive", null],
             "f": {"hue": ["olive", null], "label": ["k7", null], "ord": ["a7", null]}}]}"#;
            admit_as(&engine, "A", &json(swap)).await;
            engine.wall().set(EpochMs::new(100_000).unwrap());

            let forks = fork_tree(stores, calls(&engine));
            let moved = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([1; 16]),
                    &fork,
                )
                .await;
            let trees = alive_trees(stores, "B").await;
            let again = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([2; 16]),
                    &fork,
                )
                .await;
            let written = stages(tables, "B", "req-1").await;

            let source_moved = Err(CallRefusal::Own(ForkError::SourceMoved { tree: source }));
            assert_eq!(answered(running), Err(CallRefusal::RequestRunning));
            assert_eq!(
                [moved, again].map(answered),
                [source_moved.clone(), source_moved]
            );
            assert_eq!(trees, Vec::<String>::new());
            let content = format!(r#"{{"content":"{}"}}"#, root.text());
            assert_eq!(
                written,
                [
                    "opening".to_owned(),
                    content,
                    r#"{"deaths":true}"#.to_owned(),
                    r#"refused "stale""#.to_owned(),
                ]
            );
        },
    )
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_cut_short_never_copies_a_subtree_its_opening_did_not_plant() {
    with_postgres(
        "fork_resumes_a_revival",
        async |stores, tables, _options| {
            let engine = engine(stores, &anns_roadmap_with_hidden_subtree()).await;
            let bob = AccountId::new("B");
            let request = RequestId::new("req-1").unwrap();
            let source = tree("t_0000000000000001");
            let fork = ForkRequest::new(source);

            let cut = fork_tree(
                stores,
                CutCalls {
                    calls: calls(&engine),
                    cut_at: 1,
                },
            );
            let running = cut
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([0; 16]),
                    &fork,
                )
                .await;

            let revival = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "node", "id": "x",
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", null]}]}"#;
            admit_as(&engine, "A", &json(revival)).await;
            engine.wall().set(EpochMs::new(100_000).unwrap());

            let forks = fork_tree(stores, calls(&engine));
            let moved = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([1; 16]),
                    &fork,
                )
                .await;
            let trees = alive_trees(stores, "B").await;
            let written = stages(tables, "B", "req-1").await;

            assert_eq!(answered(running), Err(CallRefusal::RequestRunning));
            assert_eq!(
                answered(moved),
                Err(CallRefusal::Own(ForkError::SourceMoved { tree: source }))
            );
            assert_eq!(trees, Vec::<String>::new());
            assert_eq!(
                written,
                [
                    "opening".to_owned(),
                    r#"{"deaths":true}"#.to_owned(),
                    r#"refused "stale""#.to_owned(),
                ]
            );
        },
    )
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_cut_short_after_a_finished_copy_whose_source_died_since_kills_the_copies_it_wrote()
{
    with_postgres("fork_resumes_a_death", async |stores, tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let seed = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16]));
        let root = seed.copy(source);
        let inner = seed.copy(tree("t_0000000000000002"));
        let fork = ForkRequest::new(source);

        let cut = fork_tree(
            stores,
            CutCalls {
                calls: calls(&engine),
                cut_at: 3,
            },
        );
        let running = cut
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([0; 16]),
                &fork,
            )
            .await;
        let cut_roadmaps = bobs_roadmaps(stores).await;

        kill(stores, &engine, "A", tree("t_0000000000000002")).await;
        engine.wall().set(EpochMs::new(100_000).unwrap());

        let forks = fork_tree(stores, calls(&engine));
        let moved = forks
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([1; 16]),
                &fork,
            )
            .await;
        let trees = alive_trees(stores, "B").await;
        let written = stages(tables, "B", "req-1").await;

        assert_eq!(answered(running), Err(CallRefusal::RequestRunning));
        assert_eq!(cut_roadmaps, []);
        assert_eq!(
            answered(moved),
            Err(CallRefusal::Own(ForkError::SourceMoved {
                tree: tree("t_0000000000000002")
            }))
        );
        assert_eq!(trees, Vec::<String>::new());
        let stage = |name: &str, copy: TreeId| format!(r#"{{"{name}":"{}"}}"#, copy.text());
        assert_eq!(
            written,
            [
                "opening".to_owned(),
                stage("content", root),
                stage("content", inner),
                r#"{"deaths":true}"#.to_owned(),
                r#"refused "stale""#.to_owned(),
            ]
        );
    })
    .await;
}

// Bob's fork of Ann's long roadmap: its receipt, his standing roadmaps and how many admits the call took.
struct LongFork {
    forked: Forked,
    copied: Vec<Copied>,
    admits: usize,
}

async fn long_fork(stores: &InPostgres, tables: &PgPool, steps: usize, chars: usize) -> LongFork {
    let engine = engine(stores, &anns_long_roadmap(steps, chars, &[])).await;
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
    let admits = stages(tables, "B", "req-1").await.len();

    LongFork {
        forked: forked.unwrap(),
        copied,
        admits,
    }
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_sleeper_waking_after_a_resend_stored_the_deaths_of_its_copies_ends_source_moved_like_every_later_resend()
 {
    with_postgres("fork_wakes_a_sleeper", async |stores, tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);
        let fork = ForkRequest::new(source);
        let held = Mutex::new(None);

        let sleeping = fork_tree(
            stores,
            HeldCalls {
                calls: CutCalls {
                    calls: calls(&engine),
                    cut_at: 2,
                },
                held: &held,
            },
        );
        let running = sleeping
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([0; 16]),
                &fork,
            )
            .await;

        let rename = r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Renamed roadmap", null]}}]}"#;
        admit_as(&engine, "A", &json(rename)).await;
        engine.wall().set(EpochMs::new(100_000).unwrap());

        let taker = fork_tree(
            stores,
            CutCalls {
                calls: calls(&engine),
                cut_at: 3,
            },
        );
        let taken = taker
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([1; 16]),
                &fork,
            )
            .await;
        engine.wall().set(EpochMs::new(200_000).unwrap());

        let sleeper = held.lock().unwrap().take().unwrap();
        let woke = calls(&engine).call(&bob, Some(&request), sleeper).await.unwrap();

        let forks = fork_tree(stores, calls(&engine));
        let resent = forks
            .run(
                &bob,
                &[Grant::Write],
                Some(&request),
                Entropy::new([2; 16]),
                &fork,
            )
            .await;
        let trees = alive_trees(stores, "B").await;
        let written = stages(tables, "B", "req-1").await;

        let source_moved = CallRefusal::Own(ForkError::SourceMoved { tree: source });
        assert_eq!(
            [running, taken].map(answered),
            [
                Err(CallRefusal::RequestRunning),
                Err(CallRefusal::RequestRunning)
            ]
        );
        assert_eq!(woke, CallAnswer::Refused(source_moved.clone()));
        assert_eq!(answered(resent), Err(source_moved));
        assert_eq!(trees, Vec::<String>::new());
        let content = format!(r#"{{"content":"{}"}}"#, root.text());
        assert_eq!(
            written,
            [
                "opening".to_owned(),
                content,
                r#"{"deaths":true}"#.to_owned(),
                r#"refused "stale""#.to_owned(),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_cut_short_whose_new_owner_deleted_its_copy_answers_copy_gone_to_each_resend() {
    with_postgres(
        "fork_resumes_a_deleted_copy",
        async |stores, tables, _options| {
            let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
            let bob = AccountId::new("B");
            let request = RequestId::new("req-1").unwrap();
            let source = tree("t_0000000000000001");
            let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);
            let fork = ForkRequest::new(source);

            let cut = fork_tree(
                stores,
                CutCalls {
                    calls: calls(&engine),
                    cut_at: 2,
                },
            );
            let running = cut
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([0; 16]),
                    &fork,
                )
                .await;

            kill(stores, &engine, "B", root).await;
            engine.wall().set(EpochMs::new(100_000).unwrap());

            let forks = fork_tree(stores, calls(&engine));
            let resumed = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([1; 16]),
                    &fork,
                )
                .await;
            let again = forks
                .run(
                    &bob,
                    &[Grant::Write],
                    Some(&request),
                    Entropy::new([2; 16]),
                    &fork,
                )
                .await;
            let trees = alive_trees(stores, "B").await;
            let written = stages(tables, "B", "req-1").await;

            let copy_gone = Err(CallRefusal::Own(ForkError::CopyGone { tree: root }));
            assert_eq!(answered(running), Err(CallRefusal::RequestRunning));
            assert_eq!(
                [resumed, again].map(answered),
                [copy_gone.clone(), copy_gone]
            );
            assert_eq!(trees, Vec::<String>::new());
            let content = format!(r#"{{"content":"{}"}}"#, root.text());
            assert_eq!(
                written,
                [
                    "opening".to_owned(),
                    content,
                    r#"refused "scope-dead""#.to_owned(),
                ]
            );
        },
    )
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_owner_fork_cut_short_whose_owner_retargeted_a_pointer_since_kills_every_copy_and_answers_source_moved()
 {
    with_postgres("fork_resumes_a_moved_pointer", async |stores, tables, _options| {
        let engine = engine(stores, &anns_roadmap_with_a_pointer()).await;
        let ann = AccountId::new("A");
        let request = RequestId::new("req-1").unwrap();
        let source = tree("t_0000000000000001");
        let root = IdSeed::new(&ann, Some(&request), Entropy::new([0; 16])).copy(source);
        let fork = ForkRequest::new(source);

        let cut = fork_tree(
            stores,
            CutCalls {
                calls: calls(&engine),
                cut_at: 2,
            },
        );
        let running = cut.run(&ann, &[Grant::Write], Some(&request), Entropy::new([0; 16]), &fork).await;

        let retarget = r#"{"scope": "self/overlay/t_0000000000000001", "d": [{"t": "pointer", "id": "a",
            "life": ["alive", null], "f": {"opens": ["t_0000000000000003", null]}}]}"#;
        admit_as(&engine, "A", &json(retarget)).await;
        engine.wall().set(EpochMs::new(100_000).unwrap());

        let forks = fork_tree(stores, calls(&engine));
        let moved = forks.run(&ann, &[Grant::Write], Some(&request), Entropy::new([1; 16]), &fork).await;
        let trees = alive_trees(stores, "A").await;
        let written = stages(tables, "A", "req-1").await;

        assert_eq!(answered(running), Err(CallRefusal::RequestRunning));
        assert_eq!(
            answered(moved),
            Err(CallRefusal::Own(ForkError::SourceMoved { tree: source }))
        );
        assert_eq!(
            trees,
            ["t_0000000000000001", "t_0000000000000002", "t_0000000000000003"]
        );
        let content = format!(r#"{{"content":"{}"}}"#, root.text());
        assert_eq!(
            written,
            [
                "opening".to_owned(),
                content,
                r#"{"deaths":true}"#.to_owned(),
                r#"refused "stale""#.to_owned(),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_whose_request_stored_no_fork_answer_fails_for_good_named_by_its_request_and_code() {
    with_postgres("fork_reads_a_foreign_answer", async |stores, _tables, _options| {
        let engine = engine(stores, &anns_roadmap("public", &["build"])).await;
        let source = tree("t_0000000000000001");
        let fork = ForkRequest::new(source);
        let args = json(r#"{"id": "", "source": "t_0000000000000001", "title": ""}"#);
        let rename = json(
            r#"{"scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Renamed roadmap", null]}}]}"#,
        );

        for account in ["A", "B"] {
            let account = EngineAccount::new(account).unwrap();
            let admits = InOrder::new(FixedIntent::new(&rename));
            let called = engine.engine().call(&account, Some("req-1"), "fork", &args, &admits);
            called.await.unwrap();
        }

        let forks = fork_tree(stores, calls(&engine));
        let request = RequestId::new("req-1").unwrap();
        let mut failures = Vec::new();
        for account in ["A", "B"] {
            let account = AccountId::new(account);
            let failed = forks.run(&account, &[Grant::Write], Some(&request), Entropy::new([0; 16]), &fork).await;
            failures.push(failed.unwrap_err().to_string());
        }

        assert_eq!(
            failures,
            [
                "the fork's request req-1 holds an answer with no receipt: the fork failed for good",
                "the fork's request req-1 holds a refusal no fork makes, `forbidden`: the fork failed for good",
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_past_what_one_push_holds_lands_whole_an_intent_of_at_most_a_push_at_a_time() {
    with_postgres("fork_past_a_push", async |stores, tables, _options| {
        let source = tree("t_0000000000000001");
        let bob = AccountId::new("B");
        let request = RequestId::new("req-1").unwrap();
        let root = IdSeed::new(&bob, Some(&request), Entropy::new([0; 16])).copy(source);

        let long = long_fork(stores, tables, 600, 8_000).await;

        let expected = Forked::new(
            root,
            BTreeMap::from([(source, root)]),
            reader_heads(BTreeMap::from([(source, TreeSeq::new(1))])),
        );
        assert_eq!(long.forked, expected);
        assert_eq!(long.copied, [Copied::new(root, "Long", 600)]);
        assert_eq!(long.admits, 5);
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

        let long = long_fork(stores, tables, 10_000, 16_000).await;

        let expected = Forked::new(
            root,
            BTreeMap::from([(source, root)]),
            reader_heads(BTreeMap::from([(source, TreeSeq::new(1))])),
        );
        assert_eq!(long.forked, expected);
        assert_eq!(long.copied, [Copied::new(root, "Long", 10_000)]);
        assert_eq!(long.admits, 80);
    })
    .await;
}
