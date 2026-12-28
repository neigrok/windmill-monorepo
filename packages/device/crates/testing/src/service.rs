use std::sync::Arc;

use device_kit::syncing::orders::{Question, Request};
use gym_service::binding::{GymBinding, GymElsewhere};
use gym_service::commands::dispatch::GymCommands;
use gym_service::desk::GymDesk;
use gym_service::errors::WireRefusals;
use gym_service::rules::GymRules;
use gym_service::seeds::SeedList;
use journal_service::binding::JournalBinding;
use journal_service::rules::JournalRules;
use roadmap_service::binding::RoadmapBinding;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::jcs::Canonical;
use sync_core::limits::ByteCount;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::credentials::MemoryCredentials;
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_memory::store::{MemoryProductStorage, MemoryStore, finished};
use sync_memory::tables::{AccountTable, Tables};
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::envelope::{Answer, Received};
use sync_server::ports::inverse::{Inverses, NoInverses};
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{
    Binding, Commands, Elsewhere, NoCommands, NothingElsewhere, Rules, TypeTable,
};
use sync_server::ports::store::Epoch;
use sync_server::runtimes::InlineRuntime;

use crate::no_tables::NoTables;

// One product's service as a phone meets it: its own rules over the rails, in memory. Whoever a request is made as has a session here.
pub trait Service {
    // What it answers at a moment: a status and a body.
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>);

    // Every record it holds, as `scope type id`, in order.
    fn records(&self) -> Vec<String>;
}

// What was asked at a door, as whoever hears it over a line makes it out.
pub fn question(door: &str, body: &[u8]) -> Question {
    match door {
        "/v1/sync/hello" => Question::Hello,
        "/v1/sync/push" => Question::Push(Canonical::parse(body).unwrap()),
        "/v1/sync/pull" => Question::Pull(Canonical::parse(body).unwrap()),
        door => panic!("no door stands at {door}"),
    }
}

struct Served<R, C, I, E> {
    engine: Engine<MemoryStore<()>, R, C, I, E, NoTables, InlineRuntime>,
    wall: Arc<MemoryClock>,
    session_replicas: MemorySessionReplicas,
}

impl<R, C, I, E> Served<R, C, I, E> {
    fn new(epoch: &str, binding: Binding<R, C, I, E, NoTables>) -> Served<R, C, I, E> {
        let epoch = Epoch::new(epoch).unwrap();
        let tables = Tables::new(epoch.clone(), AccountTable::default(), ());
        let store = MemoryStore::new(Arc::clone(binding.registry()), tables).unwrap();
        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));

        let engine = Engine::new(
            ServedStore::new(store, epoch),
            binding,
            EngineClock::new(ServerClock::new(0, 0).unwrap(), wall.clone()),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            InlineRuntime::new(),
        );
        Served {
            engine: engine.unwrap(),
            wall,
            session_replicas: MemorySessionReplicas::new(),
        }
    }
}

impl<R, C, I, E> Service for Served<R, C, I, E>
where
    R: Rules<MemoryProductStorage<()>>,
    C: Commands<MemoryProductStorage<()>>,
    I: Inverses<MemoryProductStorage<()>>,
    E: Elsewhere<MemoryProductStorage<()>>,
{
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        let server_now = EpochMs::new(server_now).unwrap();
        self.wall.set(server_now);

        let account = request.account().clone();
        let session = SessionId::new(account.as_str());
        let expires_at = EpochMs::new(server_now.get() + 1).unwrap();
        let session = Session::new(session, account, expires_at);
        let credentials =
            MemoryCredentials::new(self.wall.clone()).with_session("a-session", session);

        let schema = request.schema().to_string();
        let headers = [("Authorization", b"Bearer a-session".as_slice())];
        let body = request.body().unwrap_or_default().as_bytes();
        let received = Received::new(Some(&schema), &headers, body);
        let answered = match request.path() {
            "/v1/sync/hello" => {
                let hello = Hello::new(self.engine.store(), &credentials);
                finished(hello.run(&received, server_now))
            }
            "/v1/sync/push" => {
                let limits = PushLimits::new();
                let push = Push::new(&self.engine, &credentials, &self.session_replicas, limits);
                finished(push.run(&received, server_now))
            }
            "/v1/sync/pull" => {
                let limits = PullLimits::new().with_page_bytes(ByteCount::new(16_384));
                let pull = Pull::new(self.engine.store(), &credentials, &self.engine, limits);
                finished(pull.run(&received, server_now))
            }
            path => panic!("no door stands at {path}"),
        };

        let answer: Answer = answered.unwrap();
        let body = answer.body().as_str().as_bytes().to_vec();
        (answer.status().get(), body)
    }

    // One that was deleted leaves a row with no record in it.
    fn records(&self) -> Vec<String> {
        let tables = self.engine.store().snapshot().unwrap();
        let records = tables.rows().all().filter_map(|write| {
            let stored = write.stored_row();
            let row = stored.row().unwrap()?;
            let scope = stored.address().scope().as_str();
            let type_name = row.type_decl().name();
            Some(format!(
                "{scope} {type_name} {}",
                row.id().canonical().as_str()
            ))
        });
        records.collect()
    }
}

pub fn journal() -> Box<dyn Service> {
    journal_in("ep-1")
}

// The journal's in an epoch of its own, as one that was restored is.
pub fn journal_in(epoch: &str) -> Box<dyn Service> {
    let journal = JournalBinding::new().unwrap();
    let registry = journal.registry().clone();
    let declarations = TypeTable::new(JournalBinding::PRODUCT, registry.clone()).unwrap();

    let binding = Binding::new(
        registry.clone(),
        JournalRules::new(Arc::new(declarations)),
        NoCommands::new(&registry).unwrap(),
        NoInverses::new(&registry).unwrap(),
        NothingElsewhere,
        NoTables,
        JournalBinding::revisions_kept(),
    );
    Box::new(Served::new(epoch, binding.unwrap()))
}

pub fn gym() -> Box<dyn Service> {
    let gym = GymBinding::new().unwrap();
    let registry = gym.registry().clone();
    let declarations = gym.declarations().clone();
    let refusals = Arc::new(WireRefusals::new(&registry).unwrap());
    let seeds = Arc::new(SeedList::new().unwrap().seeds().unwrap());
    let desk = GymDesk::new(
        declarations.clone(),
        refusals.clone(),
        seeds.clone(),
        Arc::new(NoTables),
        Arc::new(NoTables),
    );

    let binding = Binding::new(
        registry.clone(),
        GymRules::new(declarations.clone(), refusals, seeds.clone()),
        GymCommands::new(desk).unwrap(),
        NoInverses::new(&registry).unwrap(),
        GymElsewhere::new(declarations, seeds),
        NoTables,
        GymBinding::REVISIONS_KEPT,
    );
    Box::new(Served::new("ep-1", binding.unwrap()))
}

pub fn roadmap() -> Box<dyn Service> {
    let roadmap = RoadmapBinding::new().unwrap();

    Box::new(Served::new("ep-1", roadmap.into_binding(NoTables).unwrap()))
}
