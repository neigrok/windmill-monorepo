use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Heard, Query, Request};
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::errors::AnswerError;
use sync_replica::given::Given;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::model::device::Device;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::outcome::{
    Answer, Decided, DecidedAnswer, Decision, Event, Next, Reading, StoreChange, Telemetry,
};
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::store::key::Key;
use sync_replica::store::slice::{Answered, Slice};

use crate::errors::HostError;
use crate::replica::client_steps::{StepCall, StepHost, StepHosts, VectorTerms, starting_actor};
use crate::replica::memory_store::MemoryStore;
use crate::replica::probe_hooks::ProbeHooks;

// A host in memory that makes the replica's calls themselves, as a phone's does: one store, the instance each of its tabs holds between two calls, and the loop every host runs for a call.
pub struct MemoryHost<'r> {
    replica: &'r Replica,
    products: Arc<dyn ProductHooks>,
    store: MemoryStore,
    // Each tab's instance by the actor its engine started with. A tab that never asked has one that only started.
    tabs: BTreeMap<EngineActor, Instance>,
    // What its decisions told whoever observes the engine, in order.
    events: Vec<Canonical>,
    // What they reported to whoever runs the service, in order.
    telemetry: Vec<Canonical>,
    // The most rounds a decision of each kind of request took.
    most_rounds: BTreeMap<&'static str, usize>,
    // What its decisions moved in what the active replica's views show, in order: one for each that moved anything.
    changes: Vec<Canonical>,
}

impl<'r> MemoryHost<'r> {
    pub fn new(replica: &'r Replica) -> Self {
        Self {
            replica,
            products: Arc::new(ProbeHooks),
            store: MemoryStore::new(),
            tabs: BTreeMap::new(),
            events: Vec::new(),
            telemetry: Vec::new(),
            most_rounds: BTreeMap::new(),
            changes: Vec::new(),
        }
    }

    // The same host, whose products have these hooks in place of the probe's own.
    pub fn with_products(self, products: Arc<dyn ProductHooks>) -> Self {
        Self { products, ..self }
    }

    // A host over a store as another left it: what a process finds that opens a store again, with no instance of the one before.
    pub fn reopened(replica: &'r Replica, store: MemoryStore) -> Self {
        Self {
            store,
            ..Self::new(replica)
        }
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    // The instance of the host's first tab.
    pub fn instance(&self) -> Instance {
        self.tab(starting_actor())
    }

    // The instance a tab holds: what its last decision answered, and before any the one its engine started with.
    pub fn tab(&self, actor: EngineActor) -> Instance {
        let held = self.tabs.get(&actor).cloned();
        held.unwrap_or_else(|| Instance::new(actor))
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // One decision inside one transaction: evaluated again over what each `Lacks` names, then applied whole or not at all. The instance it answers is adopted by its tab once its writes are in.
    pub fn decide(&mut self, call: &Call) -> Result<Decided, HostError> {
        let kind = call.request().name();
        let mut call = call.clone();
        let mut rounds = Rounds::new(kind);
        let mut loaded = Slice::default();

        let decided = loop {
            match self.replica.decide(&call, loaded) {
                Decision::Decided(decided) => break *decided,
                Decision::Lacks(lacks, read) => {
                    // This host mints no id and draws no byte: whoever made the call makes it again with what it lacks.
                    if !lacks.ids().is_empty() {
                        let kinds = lacks.ids().iter().map(|kind| kind.name().into()).collect();
                        return Err(HostError::LacksIds { call: kind, kinds });
                    }
                    if lacks.draws() > 0 {
                        return Err(HostError::LacksDraws {
                            call: kind,
                            draws: lacks.draws(),
                        });
                    }

                    if let Some(question) = lacks.question() {
                        rounds.ask(question)?;
                        call = call.with_hook_answer(question.answered_by(self.products.as_ref()));
                        loaded = read;
                        continue;
                    }

                    rounds.open(lacks.rows())?;
                    let answered = lacks.rows().iter().map(|selection| self.store.load(selection));
                    let answered: Result<Vec<Answered>, AnswerError> = answered.collect();
                    loaded = read.with(answered.map_err(HostError::Answer)?);
                }
                Decision::Refused(refusal) => return Err(HostError::Refused(refusal)),
                Decision::Forgets(unread) => return Err(HostError::Forgets(unread.canonical())),
                Decision::Corrupt(error) => return Err(HostError::Corrupt(error)),
            }
        };

        self.store.apply(decided.writes());
        if let Some(instance) = decided.instance() {
            self.tabs.insert(*instance.actor(), instance.clone());
        }
        self.events.extend(decided.events().iter().map(Event::canonical));
        self.telemetry.extend(decided.telemetry().iter().map(Telemetry::canonical));
        self.changes.extend(decided.change().map(StoreChange::canonical));
        let most = self.most_rounds.entry(kind).or_default();
        *most = rounds.count().max(*most);
        Ok(decided)
    }

    // What a tab makes of something heard from outside the store, whose instance it adopts.
    pub fn hear(&mut self, heard: &Heard) -> Next {
        let prepared = self.replica.prepare(heard, self.instance());
        self.tabs.insert(*prepared.instance().actor(), prepared.instance().clone());
        prepared.next().clone()
    }

    // One query inside one read transaction, by the same loop: a read lacks as a decision does, and writes nothing.
    pub fn read<Q: TypedQuery>(&self, query: &Q) -> Result<Q::Answer, HostError> {
        self.read_over(None, query)
    }

    // The same query over what an act so far would leave.
    pub fn read_through(&self, act: &CommitAct, query: &Query) -> Result<Answer, HostError> {
        self.read_over(Some(act), query)
    }

    fn read_over<Q: TypedQuery>(
        &self,
        act: Option<&CommitAct>,
        query: &Q,
    ) -> Result<Q::Answer, HostError> {
        let mut rounds = Rounds::new(query.name());
        let mut loaded = Slice::default();

        loop {
            let reading = match act {
                Some(act) => self.replica.read_through(act, query, &loaded),
                None => self.replica.read(query, &loaded),
            };
            match reading {
                Reading::Answered(answer) => return Ok(answer),
                Reading::Lacks(lacks) => {
                    // This host mints no id and draws no byte: whoever made the call makes it again with what it lacks.
                    if !lacks.ids().is_empty() {
                        let kinds = lacks.ids().iter().map(|kind| kind.name().into()).collect();
                        let call = query.name();
                        return Err(HostError::LacksIds { call, kinds });
                    }
                    if lacks.draws() > 0 {
                        let call = match lacks.is_of_the_act() {
                            true => CommitAct::NAME,
                            false => query.name(),
                        };
                        return Err(HostError::LacksDraws {
                            call,
                            draws: lacks.draws(),
                        });
                    }

                    rounds.open(lacks.rows())?;
                    let answered = lacks.rows().iter().map(|selection| self.store.load(selection));
                    let answered: Result<Vec<Answered>, AnswerError> = answered.collect();
                    loaded = loaded.with(answered.map_err(HostError::Answer)?);
                }
                Reading::ActRefused(refusal) => {
                    return Err(HostError::ActRefused(refusal.canonical()));
                }
                Reading::Refused(refusal) => return Err(HostError::Refused(refusal)),
                Reading::Forgets(unread) => return Err(HostError::Forgets(unread.canonical())),
                Reading::Corrupt(error) => return Err(HostError::Corrupt(error)),
            }
        }
    }

    // A vector's given state: its device, seeded through `decide` as every write is made.
    pub fn seed(&mut self, device: Device) -> Result<(), HostError> {
        let call = Call::new(Request::SeedDevice(SeedDevice::new(device)));
        self.decide(&call)?;
        Ok(())
    }

    // One turn of a call of the table, with what was decided of it: the turn of an engine start that goes on from where the one before keyed the store through, and of any other call its only one.
    pub fn decide_step(
        &mut self,
        call: &StepCall,
        keyed_through: Option<Key>,
    ) -> Result<Decided, HostError> {
        let given = Given::new(
            call.tab().map(|tab| self.tab(tab)),
            call.moment().cloned(),
            call.gesture_ids().map(<[GestureId]>::to_vec),
            call.draws().map(<[u8]>::to_vec),
        );
        let given = given.with_minted(
            call.replica_ids().map(<[ReplicaId]>::to_vec),
            call.actors().map(<[EngineActor]>::to_vec),
            call.fork_guards().map(<[ForkGuard]>::to_vec),
        );
        let given = given.with_keyed_through(keyed_through);
        let given = given.with_body(call.body().map(<[u8]>::to_vec));
        let request = Request::decode(self.replica.registry(), call.name(), call.args(), given);
        let request = request.map_err(HostError::Arguments)?;

        self.decide(&Call::new(request))
    }

    // The device the store holds, read through `read` from its bodies and from nothing else.
    pub fn device(&self) -> Result<Device, HostError> {
        match self.read(&Query::Device(DeviceQuery::Stored))? {
            Answer::Device(device) => Ok(*device),
            Answer::View(_)
            | Answer::Subscriptions(_)
            | Answer::Binding(_)
            | Answer::Head(_)
            | Answer::Records(_)
            | Answer::Spent(_)
            | Answer::RecordId(_)
            | Answer::DeviceRows(_)
            | Answer::Room(_)
            | Answer::LastPlace(_)
            | Answer::AnchorPlace(_)
            | Answer::Pulled(_)
            | Answer::Notices(_)
            | Answer::UnsentWrites(_)
            | Answer::QueuedCommands(_)
            | Answer::PendingRecords(_)
            | Answer::UndoOffers(_)
            | Answer::AnonCount(_)
            | Answer::CleanupOwed(_)
            | Answer::Standing(_)
            | Answer::Due(_)
            | Answer::Freshness(_) => {
                unreachable!("a query for the device is answered the device")
            }
        }
    }
}

// A call of the table is read by the request or the query it names, as the door reads it, and handed what the table names: the instance as the value its tab holds, the clocks' reading, the gesture ids, the random bytes, and the replica ids, actors and fork guards minted for it.
impl StepHost for MemoryHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let mut decided = self.decide_step(call, None)?;
        while let Some(keyed_through) = decided.next().keyed_through().cloned() {
            decided = self.decide_step(call, Some(keyed_through))?;
        }

        // An answer of the server's may take more turns than one, each with the instance the one before answered.
        let mut turns = 1;
        while decided.next().again() && call.goes_on_after(turns) {
            decided = self.decide_step(&call.next_turn(), None)?;
            turns += 1;
        }

        let answer = decided.answer().map(DecidedAnswer::canonical);
        Ok(answer.unwrap_or_else(|| Canonical::new(&Json::Null)))
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        let given = Given::new(
            call.tab().map(|tab| self.tab(tab)),
            call.moment().cloned(),
            call.gesture_ids().map(<[GestureId]>::to_vec),
            call.draws().map(<[u8]>::to_vec),
        );
        let given = given.with_minted(
            call.replica_ids().map(<[ReplicaId]>::to_vec),
            call.actors().map(<[EngineActor]>::to_vec),
            call.fork_guards().map(<[ForkGuard]>::to_vec),
        );
        let query = Query::decode(self.replica.registry(), call.name(), call.args(), given);
        let query = query.map_err(HostError::Arguments)?;

        let Some(act) = call.act() else {
            return Ok(self.read(&query)?.canonical());
        };
        let given = Given::new(
            act.tab().map(|tab| self.tab(tab)),
            act.moment().cloned(),
            act.gesture_ids().map(<[GestureId]>::to_vec),
            act.draws().map(<[u8]>::to_vec),
        );
        let act = Request::decode(self.replica.registry(), act.name(), act.args(), given);
        let Request::CommitAct(act) = act.map_err(HostError::Arguments)? else {
            unreachable!("a query is read through an act")
        };
        Ok(self.read_through(&act, &query)?.canonical())
    }

    fn events(&self) -> &[Canonical] {
        &self.events
    }

    fn telemetry(&self) -> &[Canonical] {
        &self.telemetry
    }

    fn changes(&self) -> &[Canonical] {
        &self.changes
    }
}

// Each vector's host makes the replica's calls themselves.
impl StepHosts for Replica {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(MemoryHost::new(self))
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        Box::new(HostsUnderTerms::new(self, terms))
    }
}

// The hosts of a vector that says something of its own.
struct HostsUnderTerms {
    replica: Replica,
    products: Arc<dyn ProductHooks>,
}

impl HostsUnderTerms {
    fn new(replica: &Replica, terms: VectorTerms) -> Self {
        let replica = replica.with_limits(terms.limits());
        let Ok(replica) = replica.with_hooks(terms.products().hooks()) else {
            unreachable!("a vector's hooks read kinds the probe declares");
        };
        Self {
            replica,
            products: Arc::clone(terms.products()),
        }
    }
}

impl StepHosts for HostsUnderTerms {
    fn open(&self) -> Box<dyn StepHost + '_> {
        let host = MemoryHost::new(&self.replica);
        Box::new(host.with_products(Arc::clone(&self.products)))
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        Box::new(Self::new(&self.replica, terms))
    }
}
