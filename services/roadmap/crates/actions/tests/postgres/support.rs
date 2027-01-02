use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use actions::calls::{PlannedCalls, ServerCalls};
use actions::claim_listing_refresh::ClaimListingRefresh;
use actions::errors::CallFailure;
use actions::refresh_listing::RefreshListing;
use binding::binding::{RoadmapBinding, RoadmapProjection};
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::calls::planned::{CallProgress, PlannedAdmits, PlannedCall, PlannedRefusal};
use binding::codec::RecordCodec;
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use product_roadmap::ids::{RequestId, TreeId};
use product_roadmap::plans::planned::Caller;
use product_roadmap::time::EpochMillis;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use storage::schema::MIGRATOR;
use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::families::admit::AdmitProduct;
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId as EngineAccount;
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::{KeptSection, ServerState};
use sync_postgres::store::PgStore;
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine as SyncEngine, EngineClock, ServedStore};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::clock::Clock;
use sync_server::ports::product::{Binding, NothingElsewhere};
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::runtimes::InlineRuntime;
use sync_server::threads::CallPlace;

// Roadmap admitting the rails vectors with its read models written to the `roadmap` schema.
pub struct ProjectedAdmission;

impl
    AdmitProduct<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        NothingElsewhere,
        RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
    > for ProjectedAdmission
{
    type Section = KeptSection;

    fn binding(
        &self,
    ) -> Result<
        Binding<
            RoadmapRules,
            RoadmapCommands,
            RoadmapInverses,
            NothingElsewhere,
            RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
        >,
        StateError,
    > {
        let binding = RoadmapBinding::new().map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })?;
        let projection = RoadmapProjection::new(
            Arc::clone(binding.codec()),
            PgActivity::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );

        binding.into_binding(projection).map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })
    }

    fn state_left(&self, after: &ServerState<KeptSection>) -> Result<Json, StateError> {
        after.to_json()
    }
}

pub fn admit_corpus() -> CorpusFile {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/sync/corpus"
    );
    Corpus::new(PathBuf::from(root)).read(&CorpusPath::new("admit.json")).unwrap()
}

// The listing worker's two actions over a store of the test database's own.
pub struct Worker {
    claim: ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter>,
    refresh: RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter>,
}

impl Worker {
    pub fn new(options: &PgConnectOptions) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(4);
        let store = Arc::new(PgStore::new(
            options.clone(),
            pool,
            Arc::clone(binding.registry()),
        ));
        let claim = ClaimListingRefresh::new(
            Arc::clone(&store),
            PgRefreshes::new(),
            PgBatchWriter::tables(),
        );
        let refresh = RefreshListing::new(
            store,
            Arc::clone(binding.codec()),
            PgRefreshes::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );

        Self { claim, refresh }
    }

    pub fn claim(&self) -> &ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter> {
        &self.claim
    }

    pub fn refresh(&self) -> &RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter> {
        &self.refresh
    }

    // Claims and refreshes until no listing is stale.
    pub async fn refresh_every_stale(&self) {
        while let Some(claimed) = self.claim.run(EpochMillis::new(10_000)).await.unwrap() {
            self.refresh.run(claimed.tree()).await.unwrap();
        }
    }
}

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&InPostgres, &PgPool, &PgConnectOptions) -> T,
) -> T {
    let name = format!("roadmap_pg_test_{test_name}");
    let database = ScratchDatabase::new("ROADMAP_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();
            let tables = PgPoolOptions::new()
                .max_connections(4)
                .connect_with(options.clone())
                .await
                .unwrap();
            MIGRATOR.run(&tables).await.unwrap();

            let tested = test(&stores, &tables, options).await;

            tables.close().await;
            stores.close().await;
            tested
        })
        .await
        .unwrap()
}

// Ann's roadmaps 1 to `count`, each public, of one step, and one more of hers, t_0000000000000fff, private.
pub fn public_roadmaps(count: u64) -> String {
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
    let reached = (1..=count).map(|tree| (tree, "public")).chain([(0xfff, "private")]);
    for (tree, reach) in reached.map(|(tree, reach)| (format!("t_{tree:016x}"), reach)) {
        trees.push(format!(r#"{{"t": "tree", "id": "{tree}", {alive}}}"#));
        scopes.push(format!(
            r#""tree:{tree}": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1, "counters": {{"node": 1}},
                "digest": "{zeros}", "governedBy": "acct:A/roadmap#tree#{tree}"}}"#
        ));
        rows.push(format!(
            r#""tree:{tree}": [
                {{"t": "meta", "id": "meta", "f": {{"title": ["Reading", "{stamp}"], "reach": ["{reach}", "{stamp}"]}},
                  "seq": 1, "rc": 100, "ru": 100}},
                {{"t": "node", "id": "a", {alive}, "f": {{"label": ["Big task", "{stamp}"], "ord": ["a0", "{stamp}"]}}}}]"#
        ));
    }
    rows.push(format!(r#""acct:A/roadmap": [{}]"#, trees.join(", ")));

    format!(
        r#"[{{"name": "Ann's {count} public roadmaps and a private one", "expect": {{}}, "input": {{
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

pub type Projection = RoadmapProjection<PgActivity, PgForks, PgBatchWriter>;
pub type Engine<'c> = CorpusEngine<
    'c,
    InPostgres,
    RoadmapRules,
    RoadmapCommands,
    RoadmapInverses,
    NothingElsewhere,
    Projection,
    KeptSection,
>;

// The engine's calls on a test engine of its own, as the service runs them on its threads.
pub struct EngineCalls<'e, 'c> {
    engine: &'e Engine<'c>,
    codec: Arc<RecordCodec>,
}

impl<'e, 'c> EngineCalls<'e, 'c> {
    pub fn new(engine: &'e Engine<'c>) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        EngineCalls {
            engine,
            codec: Arc::clone(binding.codec()),
        }
    }

    pub fn engine(&self) -> &'e Engine<'c> {
        self.engine
    }

    pub fn codec(&self) -> &RecordCodec {
        &self.codec
    }
}

impl ServerCalls for EngineCalls<'_, '_> {
    async fn call<C: BuiltCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
        _place: Arc<CallPlace>,
    ) -> Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure> {
        let account = EngineAccount::new(caller.account().as_str()).unwrap();
        let admits = BuiltAdmits::new(&self.codec, &*call, caller.agent());
        let request = request.map(RequestId::as_str);
        let args = call.args();

        let called = self.engine.engine().call(&account, request, call.tool(), &args, &admits);
        let admitted = called.await.map_err(CallFailure::Call)?;
        Ok(admits.answer(&admitted))
    }
}

impl PlannedCalls for EngineCalls<'_, '_> {
    async fn call<C: PlannedCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        let account = EngineAccount::new(caller.account().as_str()).unwrap();
        let progress = CallProgress::new();
        let admits = PlannedAdmits::new(&self.codec, &*call, &progress, caller.agent());
        let request = request.map(RequestId::as_str);

        let called =
            self.engine.engine().call(&account, request, call.tool(), call.args(), &admits);
        admits.answer(called.await).map_err(CallFailure::from)
    }
}

// Returns once so many sessions of the test's database wait on an advisory lock; fails after ten seconds.
pub async fn wait_for_locked(tables: &PgPool, sessions: i64) {
    let deadline = Instant::now() + Duration::from_secs(10);

    loop {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_locks where locktype = 'advisory' and not granted
               and database = (select oid from pg_database where datname = current_database())",
        )
        .fetch_one(tables)
        .await
        .unwrap();
        if waiting >= sessions {
            return;
        }
        if Instant::now() > deadline {
            panic!("waited for {sessions} sessions on an advisory lock, saw {waiting}");
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// One intent admitted as the account's own call, which nothing refuses.
pub async fn admit_as(engine: &Engine<'_>, account: &str, intent: &Json) {
    let account = EngineAccount::new(account).unwrap();
    let args = Json::parse(b"{}").unwrap();
    let admits = InOrder::new(FixedIntent::new(intent));

    let admitted = engine.engine().call(&account, None, "write", &args, &admits).await.unwrap();
    assert!(!admitted.is_refused(), "{admitted:?}");
}

// Ann's roadmap t_…1 of steps a, b, c and a dead e; t_…2 hangs from c with step d, t_…3 from d with step f.
pub fn anns_roadmap(reach: &str, kinds: &[&str]) -> Json {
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

pub fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

pub async fn engine<'c>(stores: &'c InPostgres, state: &Json) -> Engine<'c> {
    let binding = ProjectedAdmission.binding().unwrap();
    let now = EpochMs::new(10_000).unwrap();
    CorpusEngine::new(stores, state, binding, now).await.unwrap()
}

pub type EngineBeside = SyncEngine<
    PgStore,
    RoadmapRules,
    RoadmapCommands,
    RoadmapInverses,
    NothingElsewhere,
    Projection,
    InlineRuntime,
>;

// Another process's engine over the test database: a connection, gates and clock of its own beside the test engine's.
pub async fn engine_beside(options: &PgConnectOptions) -> EngineBeside {
    let binding = ProjectedAdmission.binding().unwrap();
    let pool = PgPoolOptions::new().max_connections(1);
    let store = PgStore::new(options.clone(), pool, Arc::clone(binding.registry()));

    let mut started = store.read().await.unwrap();
    let clock = started.find_clock_floor().await.unwrap().clock().unwrap();
    let epoch = started.find_epoch().await.unwrap();

    let wall: Arc<dyn Clock> = Arc::new(MemoryClock::new(EpochMs::new(10_000).unwrap()));
    let engine = SyncEngine::new(
        ServedStore::new(store, epoch),
        binding,
        EngineClock::new(clock, wall),
        Gates::new(Arc::new(MemoryKeyHash::new())),
        Arc::new(MemoryEntropy::new()),
        Arc::new(MemoryPublisher::new()),
        InlineRuntime::new(),
    );
    engine.unwrap()
}

pub fn tree(id: &str) -> TreeId {
    TreeId::new(id).unwrap()
}
