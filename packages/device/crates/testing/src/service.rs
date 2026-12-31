use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::Arc;

use device_kit::syncing::orders::{Question, Request, Socket, Speaker};
use gym_service::binding::{GymBinding, GymElsewhere};
use gym_service::commands::dispatch::GymCommands;
use gym_service::desk::GymDesk;
use gym_service::errors::WireRefusals;
use gym_service::projection::GymProjection;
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
use sync_memory::session_replicas::MemorySessionReplicas;
use sync_memory::store::{MemoryProductStorage, MemoryStore, finished};
use sync_memory::tables::{AccountTable, Tables};
use sync_server::actions::hello::Hello;
use sync_server::actions::open_live::{OpenLive, Upgrade};
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::push::{Push, PushLimits};
use sync_server::admission::gates::Gates;
use sync_server::client::ClientAddress;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::envelope::{Answer, Received};
use sync_server::live::hub::LiveHub;
use sync_server::live::inbox::Inbox;
use sync_server::live::outbox::Outbox;
use sync_server::live::subscriber::Subscriber;
use sync_server::ports::inverse::{Inverses, NoInverses};
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{
    Binding, Commands, Elsewhere, NoCommands, NothingElsewhere, Projection, Rules, TypeTable,
};
use sync_server::ports::store::Epoch;
use sync_server::runtimes::InlineRuntime;

use crate::gym_tables::{GymLog, GymTables};
use crate::no_tables::NoTables;

// One product's service as a phone meets it: its own rules over the rails, in memory. Whoever a request is made as has a session here.
pub trait Service {
    // What it answers at a moment: a status and a body.
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>);

    // Where it tells of changes as they are made. None of a service that keeps no sockets.
    fn live(&self) -> Option<&dyn LiveService>;

    // Every record that stands there, as `scope type id`, in order.
    fn records(&self) -> Vec<String>;
}

// The sockets of a service, each by a number it gave.
pub trait LiveService {
    // Opens a socket for whoever it is made as, and gives it a number. None where the service refuses it.
    fn open(&self, socket: &Socket, server_now: u64) -> Option<u64>;

    // What a phone says over a socket, taken in at once.
    fn hear(&self, socket: u64, text: &str);

    // What the service has to say over a socket, or none where it closed it.
    fn says(&self, socket: u64) -> Option<Vec<String>>;

    // The phone hung up, or the line broke.
    fn hang_up(&self, socket: u64);

    // The sockets it keeps.
    fn sockets(&self) -> Vec<u64>;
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

// A socket as its service holds it, without the connection that would carry it.
struct ServedSocket {
    inbox: Inbox,
    // None once the service has closed it.
    subscriber: Option<Subscriber>,
    outbox: Outbox,
}

struct Served<P, R, C, I, E, T> {
    engine: Engine<MemoryStore<P>, R, C, I, E, T, InlineRuntime>,
    wall: Arc<MemoryClock>,
    session_replicas: MemorySessionReplicas,
    hub: Arc<LiveHub>,
    sockets: RefCell<BTreeMap<u64, ServedSocket>>,
}

impl<P: Clone + Default + Send + Sync + 'static, R, C, I, E, T> Served<P, R, C, I, E, T> {
    fn new(epoch: &str, binding: Binding<R, C, I, E, T>) -> Served<P, R, C, I, E, T> {
        let epoch = Epoch::new(epoch).unwrap();
        let tables = Tables::new(epoch.clone(), AccountTable::default(), P::default());
        let store = MemoryStore::new(Arc::clone(binding.registry()), tables).unwrap();
        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let hub = Arc::new(LiveHub::new(wall.clone()));

        let engine = Engine::new(
            ServedStore::new(store, epoch),
            binding,
            EngineClock::new(ServerClock::new(0, 0).unwrap(), wall.clone()),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            hub.clone(),
            InlineRuntime::new(),
        );
        Served {
            engine: engine.unwrap(),
            wall,
            session_replicas: MemorySessionReplicas::new(),
            hub,
            sockets: RefCell::new(BTreeMap::new()),
        }
    }

    // Whoever a request is made as has a session, for as long as the service answers it.
    fn credentials(&self, speaker: &Speaker, expires_at: EpochMs) -> MemoryCredentials {
        let credentials = MemoryCredentials::new(self.wall.clone());
        let Speaker::Account(account) = speaker else {
            return credentials;
        };
        let session = SessionId::new(account.as_str());
        let session = Session::new(session, account.clone(), expires_at);

        credentials.with_session("a-session", session)
    }
}

impl<P, R, C, I, E, T> Service for Served<P, R, C, I, E, T>
where
    P: Clone + Default + Send + Sync + 'static,
    T: Projection<MemoryProductStorage<P>>,
    R: Rules<MemoryProductStorage<P>>,
    C: Commands<MemoryProductStorage<P>>,
    I: Inverses<MemoryProductStorage<P>>,
    E: Elsewhere<MemoryProductStorage<P>>,
{
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        let server_now = EpochMs::new(server_now).unwrap();
        self.wall.set(server_now);

        let expires_at = EpochMs::new(server_now.get() + 1).unwrap();
        let credentials = self.credentials(request.speaker(), expires_at);

        let schema = request.schema().to_string();
        let session = ("Authorization", b"Bearer a-session".as_slice());
        let headers: &[_] = match request.speaker() {
            Speaker::Nobody => &[],
            Speaker::Account(_) => &[session],
        };
        let body = request.body().unwrap_or_default().as_bytes();
        let received = Received::new(Some(&schema), headers, body);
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

    fn live(&self) -> Option<&dyn LiveService> {
        Some(self)
    }

    // One that was deleted leaves a row with a record that stands no more, or with none.
    fn records(&self) -> Vec<String> {
        let tables = self.engine.store().snapshot().unwrap();
        let records = tables.rows().all().filter_map(|write| {
            let stored = write.stored_row();
            let row = stored.row().unwrap().filter(|row| row.record().is_alive())?;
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

impl<P, R, C, I, E, T> LiveService for Served<P, R, C, I, E, T>
where
    P: Clone + Default + Send + Sync + 'static,
    T: Projection<MemoryProductStorage<P>>,
    R: Rules<MemoryProductStorage<P>>,
    C: Commands<MemoryProductStorage<P>>,
    I: Inverses<MemoryProductStorage<P>>,
    E: Elsewhere<MemoryProductStorage<P>>,
{
    fn open(&self, socket: &Socket, server_now: u64) -> Option<u64> {
        let server_now = EpochMs::new(server_now).unwrap();
        self.wall.set(server_now);

        // It lasts for as long as the test does.
        let expires_at = EpochMs::new(server_now.get() * 2).unwrap();
        let speaker = Speaker::Account(socket.account().clone());
        let credentials = self.credentials(&speaker, expires_at);
        let path = socket.path();
        let (_, schema) = path.split_once("?schema=").unwrap();
        let headers = [("Authorization", b"Bearer a-session".as_slice())];
        let received = Received::new(Some(schema), &headers, &[]);
        let nearby = ClientAddress::new(Ipv4Addr::LOCALHOST.into());
        let open_live = OpenLive::new(self.engine.store(), &credentials, &self.hub);

        match finished(open_live.run(&received, nearby, server_now)).unwrap() {
            Upgrade::Open(inbox, subscriber, outbox) => {
                let mut sockets = self.sockets.borrow_mut();
                let number = sockets.last_key_value().map_or(1, |(last, _)| last + 1);
                let subscriber = Some(subscriber);
                sockets.insert(
                    number,
                    ServedSocket {
                        inbox,
                        subscriber,
                        outbox,
                    },
                );
                Some(number)
            }
            Upgrade::Refused(_) => None,
        }
    }

    fn hear(&self, socket: u64, text: &str) {
        let mut sockets = self.sockets.borrow_mut();
        let socket = sockets.get_mut(&socket).unwrap();
        socket.inbox.receive(text.as_bytes());

        // A ping is answered as it is read, and asks nothing of whoever reads the store.
        if text.contains("sub")
            && let Some(subscriber) = socket.subscriber.take()
        {
            socket.subscriber = finished(subscriber.carry_out_next(self.engine.store()));
        }
    }

    fn says(&self, socket: u64) -> Option<Vec<String>> {
        let mut sockets = self.sockets.borrow_mut();
        let outbox = &mut sockets.get_mut(&socket)?.outbox;

        let mut said = vec![];
        while let Some(text) = outbox.take().ok()? {
            said.push(text.into_string());
        }
        Some(said)
    }

    fn hang_up(&self, socket: u64) {
        self.sockets.borrow_mut().remove(&socket);
    }

    fn sockets(&self) -> Vec<u64> {
        self.sockets.borrow().keys().copied().collect()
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
    Box::new(Served::<(), _, _, _, _, _>::new(epoch, binding.unwrap()))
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
        Arc::new(GymTables),
        Arc::new(GymTables),
    );
    let projection = GymProjection::new(
        declarations.clone(),
        Arc::new(GymTables),
        Arc::new(GymTables),
        Arc::new(GymTables),
        Arc::new(GymTables),
    );

    let binding = Binding::new(
        registry.clone(),
        GymRules::new(declarations.clone(), refusals, seeds.clone()),
        GymCommands::new(desk).unwrap(),
        NoInverses::new(&registry).unwrap(),
        GymElsewhere::new(declarations, seeds),
        projection,
        GymBinding::REVISIONS_KEPT,
    );
    Box::new(Served::<GymLog, _, _, _, _, _>::new(
        "ep-1",
        binding.unwrap(),
    ))
}

pub fn roadmap() -> Box<dyn Service> {
    let roadmap = RoadmapBinding::new().unwrap();

    Box::new(Served::<(), _, _, _, _, _>::new(
        "ep-1",
        roadmap.into_binding(NoTables).unwrap(),
    ))
}
