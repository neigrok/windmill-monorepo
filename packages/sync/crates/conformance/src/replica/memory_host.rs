use std::collections::BTreeMap;

use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Query, Request};
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::errors::AnswerError;
use sync_replica::given::Given;
use sync_replica::instance::value::Instance;
use sync_replica::model::device::Device;
use sync_replica::outcome::{Answer, Decided, DecidedAnswer, Decision, Reading};
use sync_replica::queries::device::DeviceQuery;
use sync_replica::replica::Replica;
use sync_replica::store::slice::{Answered, Slice};

use crate::errors::HostError;
use crate::replica::client_steps::{StepCall, StepHost, StepHosts, starting_actor};
use crate::replica::memory_store::MemoryStore;
use crate::replica::rounds::Rounds;

// A host in memory that makes the replica's calls themselves, as a phone's does: one store, the instance it holds between two calls, and the loop every host runs for a call.
pub struct MemoryHost<'r> {
    replica: &'r Replica,
    store: MemoryStore,
    instance: Instance,
    // The most rounds a decision of each kind of request took.
    most_rounds: BTreeMap<&'static str, usize>,
}

impl<'r> MemoryHost<'r> {
    pub fn new(replica: &'r Replica) -> Self {
        Self {
            replica,
            store: MemoryStore::new(),
            instance: Instance::new(starting_actor()),
            most_rounds: BTreeMap::new(),
        }
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // One decision inside one transaction: evaluated again over what each `Lacks` names, then applied whole or not at all. The instance it answers is adopted once its writes are in.
    pub fn decide(&mut self, call: &Call) -> Result<Decided, HostError> {
        let kind = call.request().name();
        let mut rounds = Rounds::new(kind);
        let mut loaded = Slice::default();

        let decided = loop {
            match self.replica.decide(call, loaded) {
                Decision::Decided(decided) => break decided,
                Decision::Lacks(lacks, read) => {
                    rounds.open(lacks.rows())?;
                    let answered = lacks.rows().iter().map(|selection| self.store.load(selection));
                    let answered: Result<Vec<Answered>, AnswerError> = answered.collect();
                    loaded = read.with(answered.map_err(HostError::Answer)?);
                }
                Decision::Refused(refusal) => return Err(HostError::Refused(refusal)),
                Decision::Corrupt(error) => return Err(HostError::Corrupt(error)),
            }
        };

        self.store.apply(decided.writes());
        if let Some(instance) = decided.instance() {
            self.instance = instance.clone();
        }
        let most = self.most_rounds.entry(kind).or_default();
        *most = rounds.count().max(*most);
        Ok(decided)
    }

    // One query inside one read transaction, by the same loop: a read lacks as a decision does, and writes nothing.
    pub fn read(&self, query: &Query) -> Result<Answer, HostError> {
        let mut rounds = Rounds::new(query.name());
        let mut loaded = Slice::default();

        loop {
            match self.replica.read(query, &loaded) {
                Reading::Answered(answer) => return Ok(answer),
                Reading::Lacks(lacks) => {
                    rounds.open(lacks.rows())?;
                    let answered = lacks.rows().iter().map(|selection| self.store.load(selection));
                    let answered: Result<Vec<Answered>, AnswerError> = answered.collect();
                    loaded = loaded.with(answered.map_err(HostError::Answer)?);
                }
                Reading::Refused(refusal) => return Err(HostError::Refused(refusal)),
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

    // The device the store holds, read through `read` from its bodies and from nothing else.
    pub fn device(&self) -> Result<Device, HostError> {
        match self.read(&Query::Device(DeviceQuery))? {
            Answer::Device(device) => Ok(*device),
            Answer::View(_) | Answer::Subscriptions(_) | Answer::Binding(_) | Answer::Head(_) => {
                unreachable!("a query for the device is answered the device")
            }
        }
    }
}

// A call of the table is read by the request or the query it names, as the door reads it, and handed the instance as the value this host holds.
impl StepHost for MemoryHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let given = Given::new(call.takes_instance().then(|| self.instance.clone()), None);
        let request = Request::decode(self.replica.registry(), call.name(), call.args(), given);
        let request = request.map_err(HostError::Arguments)?;

        let decided = self.decide(&Call::new(request))?;

        let answer = decided.answer().map(DecidedAnswer::canonical);
        Ok(answer.unwrap_or_else(|| Canonical::new(&Json::Null)))
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        let given = Given::new(call.takes_instance().then(|| self.instance.clone()), None);
        let query = Query::decode(call.name(), call.args(), given);
        let query = query.map_err(HostError::Arguments)?;

        let answer = self.read(&query)?;
        Ok(answer.canonical())
    }
}

// Each vector's host makes the replica's calls themselves.
impl StepHosts for Replica {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(MemoryHost::new(self))
    }
}
