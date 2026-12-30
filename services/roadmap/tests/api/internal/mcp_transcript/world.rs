use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use actions::create_subtree::CreateSubtree;
use actions::create_tree::CreateTree;
use actions::edit_account::EditAccount;
use actions::edit_tree::EditTree;
use actions::edits::StoreEdits;
use actions::reads::StoreReads;
use binding::binding::{RoadmapBinding, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use domain::addresses::AppOrigin;
use domain::batch::{Batch, VersionedBatch};
use domain::blocks::Block;
use domain::closed_roadmaps::ClosedRoadmap;
use domain::deeds::ActivityRow;
use domain::errors::BatchError;
use domain::gallery::Fork;
use domain::ids::{AccountId, GestureId, TreeId, TreeSeq};
use domain::repositories::{
    ActivityRepository, BatchWriter, BlockRepository, ClosedRoadmapRepository, ForkRepository,
};
use mcp::roadmap_tools::RoadmapTools;
use serde_json::{Value, json};
use server::engine_calls::EngineCalls;
use service_mcp::endpoint::{AnswerRoom, Endpoint, Posted};
use service_mcp::protocol::{PostedBody, TransportRefusal};
use service_mcp::tools::{AgentName, Caller, CredentialKey};
use service_shell::engine::turns::AccountTurns;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId as EngineAccount, AccountName};
use sync_core::seq::NameOrder;
use sync_http::allowance::Allowance;
use sync_memory::clock::MemoryEntropy;
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::store::{MemoryProductStorage, MemoryRead, MemoryStore, MemoryWrite};
use sync_memory::tables::{AccountTable, Tables};
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::errors::{OpenError, StoreFault};
use sync_server::ports::clock::{Clock, Entropy};
use sync_server::ports::product::NothingElsewhere;
use sync_server::ports::store::{Account, Epoch, Store};
use sync_server::runtimes::TokioRuntime;
use sync_server::threads::{CallCeiling, EngineThreads};

use crate::internal::mcp_transcript::records::{Fixture, FixtureRoadmap, StepCaller, Transcript};

type Calls = EngineCalls<
    Engine<
        SharedStore,
        RoadmapRules<UnreadTables>,
        RoadmapCommands,
        RoadmapInverses,
        NothingElsewhere,
        RoadmapProjection<UnreadTables, UnreadTables, UnreadTables>,
        TokioRuntime,
    >,
>;

// A room that holds whatever an answer takes.
struct EveryAnswer;

impl AnswerRoom for EveryAnswer {
    fn hold(&mut self, _bytes: usize) -> Result<(), TransportRefusal> {
        Ok(())
    }
}

// A room that others' answers fill.
pub struct NoAnswer;

impl AnswerRoom for NoAnswer {
    fn hold(&mut self, _bytes: usize) -> Result<(), TransportRefusal> {
        Err(TransportRefusal::NoAnswerRoom)
    }
}

// The fixture's world served as the service serves it, over the memory store: its engine, calls, edits and endpoint.
pub struct World {
    endpoint: Endpoint<
        RoadmapTools<StoreReads<SharedStore, UnreadTables>, StoreEdits<SharedStore, Calls>>,
    >,
    clock: Arc<SteppedClock>,
}

impl World {
    // Its roadmaps are founded through the endpoint itself, before the clock and the ids stand where the fixture says.
    pub async fn new(fixture: &Fixture) -> World {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::clone(binding.codec());
        let registry = Arc::clone(binding.registry());
        let projection =
            RoadmapProjection::new(Arc::clone(&codec), UnreadTables, UnreadTables, UnreadTables);
        let binding = binding.into_binding(UnreadTables, NothingElsewhere, projection).unwrap();

        let epoch = Epoch::new("ep-1").unwrap();
        let mut accounts = AccountTable::default();
        for account in fixture.accounts() {
            let id = EngineAccount::new(account.id()).unwrap();
            let name = AccountName::new(account.name()).unwrap();
            accounts.insert(Account::new(id, name, NameOrder::ZERO));
        }
        let tables = Tables::new(epoch.clone(), accounts, ());
        let store = Arc::new(MemoryStore::new(registry, tables).unwrap());

        let clock = Arc::new(SteppedClock::new(fixture.clock().step_ms()));
        let ids = Arc::new(CountedIds::new());
        let engine_clock = EngineClock::new(
            ServerClock::new(0, 0).unwrap(),
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let composed = Engine::new(
            ServedStore::new(SharedStore(Arc::clone(&store)), epoch),
            binding,
            engine_clock,
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            TokioRuntime::new(),
        );
        let composed = Arc::new(composed.unwrap());

        let workers = 2;
        let engine = Arc::new(EngineThreads::new(workers.try_into().unwrap()).unwrap());
        let allowance = Arc::new(Allowance::new(Allowance::CLIENT_HELD, workers));
        let calls = || {
            EngineCalls::new(
                AccountTurns::new(Arc::clone(&engine), Arc::clone(&allowance)),
                Arc::clone(&composed),
                Arc::clone(&codec),
            )
        };

        let door_store = Arc::new(SharedStore(store));
        let drawn = || Arc::clone(&ids) as Arc<dyn Entropy>;
        let ceiling = Arc::new(CallCeiling::new(workers));
        let edits = StoreEdits::new(
            EditTree::new(Arc::clone(&door_store), calls(), Arc::clone(&codec)),
            EditAccount::new(
                Arc::clone(&door_store),
                calls(),
                Arc::clone(&codec),
                drawn(),
            ),
            CreateTree::new(
                Arc::clone(&door_store),
                calls(),
                Arc::clone(&codec),
                drawn(),
                Arc::clone(&ceiling),
            ),
            CreateSubtree::new(
                Arc::clone(&door_store),
                calls(),
                Arc::clone(&codec),
                drawn(),
                ceiling,
            ),
        );
        let reads = StoreReads::new(door_store, codec, UnreadTables);
        let tools = RoadmapTools::new(reads, edits, AppOrigin::new(fixture.app_origin()));
        let world = World {
            endpoint: Endpoint::new("roadmap.mcp".to_owned(), tools).unwrap(),
            clock: Arc::clone(&clock),
        };

        for roadmap in fixture.roadmaps() {
            clock.start_at(roadmap.created_at());
            ids.start_at(roadmap.id());
            world.found(roadmap).await;
        }

        clock.start_at(fixture.clock().now_ms());
        ids.start_at(fixture.next_roadmap_id());
        world
    }

    // The fixture's roadmap as its owner makes it: created, then each removed kind taken out, one write each.
    pub async fn found(&self, roadmap: &FixtureRoadmap) {
        let owner = StepCaller::new(roadmap.owner(), "roadmap:read roadmap:write roadmap:delete");

        let arguments = json!({"title": roadmap.title()});
        let founding = json!({"name": "roadmap_create_tree", "arguments": arguments});
        self.answer(&owner, "tools/call", &founding).await;

        for kind in roadmap.removed_kinds() {
            let arguments = json!({"treeId": roadmap.id(), "id": kind});
            let removal = json!({"name": "roadmap_remove_kind", "arguments": arguments});
            self.answer(&owner, "tools/call", &removal).await;
        }

        let arguments = json!({"treeId": roadmap.id(), "kindFields": ["id"]});
        let reading = json!({"name": "roadmap_get_tree", "arguments": arguments});
        let read = self.answer(&owner, "tools/call", &reading).await;
        let read: Value = serde_json::from_str(&read).unwrap();
        let founded = &read["structuredContent"];
        assert_eq!(
            [
                &founded["seq"],
                &founded["tree"]["title"],
                &founded["tree"]["kinds"]
            ],
            [&json!(roadmap.seq()), &json!(roadmap.title()), &json!([])],
            "the roadmap {} does not stand as the fixture says",
            roadmap.id()
        );
    }

    // Every step in order over a world of its own, each answer the bytes its caller reads.
    pub async fn replay(transcript: &Transcript) -> Vec<String> {
        let world = World::new(transcript.fixture()).await;

        let mut answers = Vec::new();
        for step in transcript.steps() {
            answers.push(world.answer(step.caller(), step.method(), step.params()).await);
            world.clock.advance();
        }
        answers
    }

    // The bytes of the JSON-RPC result a client reads.
    pub async fn answer(&self, caller: &StepCaller, method: &str, params: &Value) -> String {
        let posted = self.post(caller, method, params, &mut EveryAnswer).await;
        let Posted::Answered(body) = posted else {
            panic!("{method} was not answered");
        };

        let answered = body.as_str();
        let result = answered
            .strip_prefix(r#"{"id":1,"jsonrpc":"2.0","result":"#)
            .and_then(|rest| rest.strip_suffix('}'));
        let Some(result) = result else {
            panic!("{method} was answered no result: {answered}");
        };
        result.to_owned()
    }

    // One message as its caller sends it, its answer held in the room given.
    pub async fn post(
        &self,
        caller: &StepCaller,
        method: &str,
        params: &Value,
        room: &mut impl AnswerRoom,
    ) -> Posted {
        let account = EngineAccount::new(caller.account()).unwrap();
        let grants = caller.scope().split(' ').map(str::to_owned).collect();
        let credential = CredentialKey::new(caller.scope());
        let caller = Caller::new(account, credential, AgentName::new("Big laptop"), grants);

        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let sent = PostedBody::new(request.to_string().as_bytes()).unwrap();
        self.endpoint.post(&caller, &sent, room).await
    }
}

// One memory store under two hands, as the doors and the engine share one database.
pub struct SharedStore(Arc<MemoryStore<()>>);

impl Store for SharedStore {
    type ProductStorage = MemoryProductStorage<()>;
    type Write = MemoryWrite<()>;
    type Read = MemoryRead<()>;

    fn registry(&self) -> &Arc<Registry> {
        self.0.registry()
    }

    fn write(
        &self,
        account: &EngineAccount,
        epoch: &Epoch,
    ) -> impl Future<Output = Result<Self::Write, OpenError>> + Send {
        self.0.write(account, epoch)
    }

    fn maintain(&self) -> impl Future<Output = Result<Self::Write, StoreFault>> + Send {
        self.0.maintain()
    }

    fn read(&self) -> impl Future<Output = Result<Self::Read, StoreFault>> + Send {
        self.0.read()
    }
}

// The fixture's clock: it stands while a call runs, and the replay moves it a step on after each.
struct SteppedClock {
    now_ms: AtomicU64,
    step_ms: u64,
}

impl SteppedClock {
    fn new(step_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(0),
            step_ms,
        }
    }

    fn start_at(&self, now_ms: u64) {
        self.now_ms.store(now_ms, Ordering::SeqCst);
    }

    fn advance(&self) {
        self.now_ms.fetch_add(self.step_ms, Ordering::SeqCst);
    }
}

impl Clock for SteppedClock {
    fn now(&self) -> EpochMs {
        EpochMs::new(self.now_ms.load(Ordering::SeqCst)).unwrap()
    }
}

// The fixture's ids: each draw is the next roadmap's id, counting up by one.
struct CountedIds {
    next: AtomicU64,
}

impl CountedIds {
    fn new() -> Self {
        Self {
            next: AtomicU64::new(0),
        }
    }

    fn start_at(&self, roadmap: &str) {
        let digits = roadmap.strip_prefix("t_").unwrap();
        self.next.store(u64::from_str_radix(digits, 16).unwrap(), Ordering::SeqCst);
    }
}

impl Entropy for CountedIds {
    fn fill(&self, bytes: &mut [u8]) {
        let drawn = self.next.fetch_add(1, Ordering::SeqCst).to_be_bytes();
        let (zeros, digits) = bytes.split_at_mut(bytes.len() - drawn.len());
        zeros.fill(0);
        digits.copy_from_slice(&drawn);
    }
}

// The activity and gallery tables, which no tool reads: they hold nothing and take every write.
struct UnreadTables;

impl<H: Send> ActivityRepository<H> for UnreadTables {
    type Fault = StoreFault;

    async fn find_by_gesture(
        &self,
        _handle: &mut H,
        _gesture: &GestureId,
        _trees: &[TreeId],
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_latest_after(
        &self,
        _handle: &mut H,
        _tree: TreeId,
        _since: TreeSeq,
        _limit: usize,
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        Ok(Vec::new())
    }
}

impl<H: Send> ForkRepository<H> for UnreadTables {
    type Fault = StoreFault;

    async fn find(&self, _handle: &mut H, _forks: &[TreeId]) -> Result<Vec<Fork>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_by_owner(
        &self,
        _handle: &mut H,
        _owner: &AccountId,
    ) -> Result<Vec<Fork>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_by_source(
        &self,
        _handle: &mut H,
        _source: TreeId,
    ) -> Result<Vec<Fork>, StoreFault> {
        Ok(Vec::new())
    }

    async fn count_by_source(&self, _handle: &mut H, _source: TreeId) -> Result<usize, StoreFault> {
        Ok(0)
    }
}

impl<H: Send> ClosedRoadmapRepository<H> for UnreadTables {
    type Fault = StoreFault;

    async fn find(
        &self,
        _handle: &mut H,
        _roots: &[TreeId],
    ) -> Result<Vec<ClosedRoadmap>, StoreFault> {
        Ok(Vec::new())
    }
}

impl<H: Send> BlockRepository<H> for UnreadTables {
    type Fault = StoreFault;

    async fn find_by_reader(
        &self,
        _handle: &mut H,
        _reader: &AccountId,
    ) -> Result<Vec<Block>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_blocked(
        &self,
        _handle: &mut H,
        _reader: &AccountId,
        _owners: &BTreeSet<AccountId>,
    ) -> Result<BTreeSet<AccountId>, StoreFault> {
        Ok(BTreeSet::new())
    }
}

impl<H: Send> BatchWriter<H> for UnreadTables {
    type Fault = StoreFault;

    async fn write(&self, _handle: &mut H, _batch: &Batch) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn save(
        &self,
        _handle: &mut H,
        _batch: &VersionedBatch,
    ) -> Result<(), BatchError<StoreFault>> {
        Ok(())
    }
}
