use std::collections::BTreeMap;

use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Query, Request};
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::errors::AnswerError;
use sync_replica::model::device::Device;
use sync_replica::outcome::{Answer, Decided, Decision, Reading};
use sync_replica::replica::Replica;
use sync_replica::store::slice::{Answered, Slice};
use sync_replica::views::view::{View, ViewKind};

use crate::errors::HostError;
use crate::replica::client_steps::{StepHost, StepHosts};
use crate::replica::memory_store::MemoryStore;
use crate::replica::rounds::Rounds;

// A host in memory that makes the replica's calls themselves, as a phone's does: one store, and the loop every host runs for a call.
pub struct MemoryHost<'r> {
    replica: &'r Replica,
    store: MemoryStore,
    // The most rounds a decision of each kind of request took.
    most_rounds: BTreeMap<&'static str, usize>,
}

impl<'r> MemoryHost<'r> {
    pub fn new(replica: &'r Replica) -> Self {
        Self {
            replica,
            store: MemoryStore::new(),
            most_rounds: BTreeMap::new(),
        }
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    pub fn most_rounds(&self) -> &BTreeMap<&'static str, usize> {
        &self.most_rounds
    }

    // One decision inside one transaction: evaluated again over what each `Lacks` names, then applied whole or not at all.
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
            }
        };

        self.store.apply(decided.writes());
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
        match self.read(&Query::Device)? {
            Answer::Device(device) => Ok(*device),
            Answer::View(_) => unreachable!("a query for the device is answered the device"),
        }
    }

    // A scope's records in the active replica, as one of the law's two views folds them.
    pub fn view(&self, scope: &ScopeRef, kind: ViewKind) -> Result<View, HostError> {
        let query = Query::View {
            scope: scope.clone(),
            kind,
        };
        match self.read(&query)? {
            Answer::View(view) => Ok(view),
            Answer::Device(_) => unreachable!("a query for a view is answered the view"),
        }
    }
}

impl StepHost for MemoryHost<'_> {
    fn seed_device(&mut self, device: &Json) -> Result<(), HostError> {
        let device = Device::decode(device, self.replica.registry()).map_err(HostError::Device)?;
        self.seed(device)
    }

    fn read_device(&self) -> Result<Canonical, HostError> {
        let device = self.device()?;
        Ok(device.canonical())
    }

    fn read_view(&self, scope: &ScopeRef, kind: ViewKind) -> Result<Canonical, HostError> {
        let view = self.view(scope, kind)?;
        Ok(view.canonical())
    }
}

// Each vector's host makes the replica's calls themselves.
impl StepHosts for Replica {
    fn open(&self) -> Box<dyn StepHost + '_> {
        Box::new(MemoryHost::new(self))
    }
}
