use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use sync_conformance::errors::HostError;
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts};
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Query, Request};
use sync_replica::decisions::commit::CommitLimits;
use sync_replica::given::Given;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::outcome::StoreChange;
use sync_replica::outcome::{DecidedAnswer, Event};
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica_sqlite::connections::{Reader, Writer};
use sync_replica_sqlite::entropy::Entropy;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::file::StoreFile;

// A phone's host in the proof: a store in a file, with the connection that writes it and one that only reads, and the instance each of its tabs holds between two calls.
pub struct SqliteHost<'r> {
    replica: &'r Replica,
    writer: Writer,
    // A reading holds its connection for itself, and the runner lends a query its host.
    reader: RefCell<Reader>,
    tabs: BTreeMap<EngineActor, Instance>,
    // What its decisions told whoever observes the engine, in order.
    events: Vec<Canonical>,
    // What they moved in what the active replica shows, in order.
    changes: Vec<Canonical>,
    // The most rounds a decision of each kind of request took.
    most_rounds: BTreeMap<&'static str, usize>,
}

impl<'r> SqliteHost<'r> {
    pub fn new(replica: &'r Replica, path: &Path) -> Self {
        let file = StoreFile::new(path);
        let writer = file.open_writer().unwrap();
        let reader = file.open_reader().unwrap();

        Self {
            replica,
            writer,
            reader: RefCell::new(reader),
            tabs: BTreeMap::new(),
            events: Vec::new(),
            changes: Vec::new(),
            most_rounds: BTreeMap::new(),
        }
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // What the call's table names beside its arguments. A tab that never asked holds an instance that only started.
    fn given(&self, call: &StepCall) -> Given {
        let instance = call.tab().map(|actor| {
            let held = self.tabs.get(&actor).cloned();
            held.unwrap_or_else(|| Instance::new(actor))
        });
        let given = Given::new(
            instance,
            call.moment().cloned(),
            call.gesture_ids().map(<[GestureId]>::to_vec),
            call.draws().map(<[u8]>::to_vec),
        );
        given.with_minted(
            call.replica_ids().map(<[ReplicaId]>::to_vec),
            call.actors().map(<[EngineActor]>::to_vec),
            call.fork_guards().map(<[ForkGuard]>::to_vec),
        )
    }

    // What ended a turn, as every host of the proof tells it. A file that did not answer is no answer of the replica's, so no vector may expect it.
    fn told(error: TurnError) -> HostError {
        match error {
            TurnError::File(fault) => panic!("the store did not answer: {fault}"),
            TurnError::Refused(refusal) => HostError::Refused(refusal),
            TurnError::Corrupt(error) => HostError::Corrupt(error),
            TurnError::NothingNew(error) => HostError::NothingNew(error),
            TurnError::LacksIds { call, kinds } => HostError::LacksIds {
                call,
                kinds: kinds.into_iter().map(|kind| kind.name().into()).collect(),
            },
            TurnError::LacksDraws { call, draws } => HostError::LacksDraws { call, draws },
            TurnError::Question(_) => unreachable!("the corpus runs no product's function"),
        }
    }
}

impl StepHost for SqliteHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let given = self.given(call);
        let request = Request::decode(self.replica.registry(), call.name(), call.args(), given);
        let request = Call::new(request.map_err(HostError::Arguments)?);

        let mut rounds = Rounds::new(call.name());
        let turn = self.writer.turn(self.replica).unwrap();
        let decided = turn.decide(request, &NoBytes, &mut rounds).map_err(Self::told)?;

        if let Some(instance) = decided.instance() {
            self.tabs.insert(*instance.actor(), instance.clone());
        }
        self.events.extend(decided.events().iter().map(Event::canonical));
        self.changes.extend(decided.change().map(StoreChange::canonical));
        let most = self.most_rounds.entry(call.name()).or_default();
        *most = rounds.count().max(*most);

        let answer = decided.answer().map(DecidedAnswer::canonical);
        Ok(answer.unwrap_or_else(|| Canonical::new(&Json::Null)))
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        let query = Query::decode(
            self.replica.registry(),
            call.name(),
            call.args(),
            self.given(call),
        );
        let query = query.map_err(HostError::Arguments)?;

        let answer = self.reader.borrow_mut().read(self.replica, &query);
        Ok(answer.map_err(Self::told)?.canonical())
    }

    fn events(&self) -> &[Canonical] {
        &self.events
    }

    fn changes(&self) -> &[Canonical] {
        &self.changes
    }
}

// The ids and the random bytes of a vector are the corpus's own, which come with the call: a decision that lacks some is told so, and is asked again with them.
struct NoBytes;

impl Entropy for NoBytes {
    fn draw(&self, _count: usize) -> Option<Vec<u8>> {
        None
    }
}

// Each vector's host keeps its store in a file of its own, in one folder that goes with the last of them.
pub struct SqliteHosts {
    replica: Replica,
    folder: Rc<ScratchFolder>,
}

impl SqliteHosts {
    pub fn new(replica: Replica, folder: ScratchFolder) -> Self {
        Self {
            replica,
            folder: Rc::new(folder),
        }
    }
}

impl StepHosts for SqliteHosts {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(SqliteHost::new(&self.replica, &self.folder.new_store()))
    }

    fn shrunk(&self, limits: CommitLimits) -> Box<dyn StepHosts> {
        Box::new(Self {
            replica: self.replica.with_limits(limits),
            folder: Rc::clone(&self.folder),
        })
    }
}
