use sync_core::declarations::registry::Registry;

use crate::call::{Call, Query, Request};
use crate::errors::Stopped;
use crate::model::device::Device;
use crate::outcome::{Answer, Decided, Decision, Lacks, Reading};
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::{Slice, SliceReader};
use crate::views::view::{View, ViewSource, ViewTypes};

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

    // The version of the store's layout, which a host opens its store by: it rises when a build writes a key or a body an older one would not read, and a store of a greater one is refused.
    pub fn layout() -> u64 {
        1
    }

    // The tables of a store, each a store of its own by its name where a host keeps them apart.
    pub fn tables() -> [Table; 12] {
        Table::ALL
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

        // What the slice answers so far: nothing where the evaluation lacked a body, and the error of a body that does not decode.
        let answered = match query {
            Query::Device => {
                let tables = Table::ALL.map(|table| Selection::new(KeySet::table(table)));
                match reader.select_all(&tables) {
                    Some(tables) => {
                        let device = Device::read(&tables.concat(), &self.registry);
                        device.map(|device| Some(Answer::Device(Box::new(device))))
                    }
                    None => Ok(None),
                }
            }
            Query::View { scope, kind } => {
                let source = ViewSource::read(&mut reader, &self.registry, scope, ViewTypes::Every);
                source.map(|source| {
                    let view = View::new(&self.registry, *kind, &source?);
                    Some(Answer::View(view))
                })
            }
        };

        // A reading that lacked anything is run again over what it named, as a decision is: nothing is answered over a body it did not load.
        let rows = reader.into_lacks();
        match answered {
            Err(error) => Reading::Corrupt(error),
            Ok(Some(answer)) if rows.is_empty() => Reading::Answered(answer),
            Ok(Some(_) | None) => Reading::Lacks(Lacks::new(rows)),
        }
    }
}
