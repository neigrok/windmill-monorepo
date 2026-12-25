use sync_core::declarations::registry::Registry;

use crate::call::{Call, Query, Request};
use crate::errors::Stopped;
use crate::model::device::Device;
use crate::outcome::{Answer, Decided, Decision, Lacks, Reading};
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::{Slice, SliceReader};

// One product's replica: the registry it decides under, and nothing that changes while its store is open.
pub struct Replica {
    registry: Registry,
}

impl Replica {
    pub fn new(registry: Registry) -> Self {
        Self { registry }
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    // One evaluation of a decision. It owns the slice: spent with the writes held against it, or given back with what it lacks.
    pub fn decide(&self, call: &Call, loaded: Slice) -> Decision {
        let mut reader = SliceReader::new(&loaded);
        let mut batch = Batch::new();

        let ended = match call.request() {
            Request::SeedDevice(seed_device) => seed_device.decide(&mut reader, &mut batch),
        };

        // An evaluation that lacked anything is run again over what it named, whatever it went on to answer.
        let rows = reader.into_lacks();
        if !rows.is_empty() {
            return Decision::Lacks(Lacks::new(rows), loaded);
        }

        match ended {
            Ok(()) => Decision::Decided(Decided::new(batch.into_writes(loaded))),
            Err(Stopped::Refused(refusal)) => Decision::Refused(refusal),
            // Stopped as lacking with no lack kept: a `Lacks` that names nothing, which a host reports as this library's bug.
            Err(Stopped::Lacking) => Decision::Lacks(Lacks::new(rows), loaded),
        }
    }

    // One evaluation of a query over a slice it borrows. A read writes nothing, so it spends nothing.
    pub fn read(&self, query: &Query, loaded: &Slice) -> Reading {
        let mut reader = SliceReader::new(loaded);

        match query {
            Query::Device => {
                let tables = Table::ALL.map(|table| Selection::new(KeySet::table(table)));
                let Some(tables) = reader.select_all(&tables) else {
                    return Reading::Lacks(Lacks::new(reader.into_lacks()));
                };

                match Device::read(&tables.concat(), &self.registry) {
                    Ok(device) => Reading::Answered(Answer::Device(Box::new(device))),
                    Err(error) => Reading::Corrupt(error),
                }
            }
        }
    }
}
