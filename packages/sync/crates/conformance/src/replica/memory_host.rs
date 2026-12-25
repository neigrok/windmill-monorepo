use std::collections::BTreeMap;

use sync_replica::call::{Call, Query, Request};
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::model::device::Device;
use sync_replica::outcome::{Answer, Decided, Decision, Lacks, Reading};
use sync_replica::replica::Replica;
use sync_replica::store::selection::Selection;
use sync_replica::store::slice::Slice;

use crate::errors::HostError;
use crate::replica::memory_store::MemoryStore;

// The rounds of one transaction: every selection it was asked for, so that a round which asks for nothing new ends it.
pub struct Rounds {
    call: &'static str,
    asked: Vec<Selection>,
    count: usize,
}

impl Rounds {
    pub fn new(call: &'static str) -> Self {
        Self {
            call,
            asked: Vec::new(),
            count: 0,
        }
    }

    // The round a `Lacks` opens. One that names nothing no earlier round was asked for would be loaded and asked again for ever.
    pub fn open(&mut self, lacks: &Lacks) -> Result<(), HostError> {
        self.count += 1;

        let new: Vec<&Selection> =
            lacks.rows().iter().filter(|selection| !self.asked.contains(selection)).collect();
        if new.is_empty() {
            return Err(HostError::NothingNew {
                call: self.call,
                round: self.count,
            });
        }

        self.asked.extend(new.into_iter().cloned());
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

// The replica's host in memory, for the proof: one store, and the loop every host runs for a call.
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
                    rounds.open(&lacks)?;
                    let answered = lacks.rows().iter().map(|selection| self.store.load(selection));
                    loaded = read.with(answered.collect());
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
                    rounds.open(&lacks)?;
                    let answered = lacks.rows().iter().map(|selection| self.store.load(selection));
                    loaded = loaded.with(answered.collect());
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
        }
    }
}
