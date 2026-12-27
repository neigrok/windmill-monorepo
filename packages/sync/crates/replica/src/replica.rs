use sync_core::declarations::registry::Registry;

use crate::call::{Call, Heard, Query, Request};
use crate::decisions::commit::CommitLimits;
use crate::errors::Stopped;
use crate::instance::value::Instance;
use crate::outcome::{Decision, Lacks, Prepared, Reading};
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::slice::{Slice, SliceReader};

// One product's replica: the registry it decides under and the bounds it holds a gesture to, and nothing that changes while its store is open.
pub struct Replica {
    registry: Registry,
    limits: CommitLimits,
}

impl Replica {
    pub fn new(registry: Registry) -> Self {
        Self {
            registry,
            limits: CommitLimits::new(),
        }
    }

    // A replica of the same registry under other bounds, which a corpus vector shrinks and no product sets.
    pub fn with_limits(&self, limits: CommitLimits) -> Self {
        Self {
            registry: self.registry.clone(),
            limits,
        }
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
            Request::Subscribe(subscribe) => {
                subscribe.decide(&self.registry, &mut reader, &mut batch)
            }
            Request::Commit(commit) => {
                commit.decide(&self.registry, &self.limits, &mut reader, &mut batch)
            }
            Request::EngineStart(start) => start.decide(&self.registry, &mut reader, &mut batch),
            Request::Dismiss(dismiss) => dismiss.decide(&self.registry, &mut reader, &mut batch),
        };

        let rows = reader.into_lacks();
        match ended {
            // A body that does not decode ends the evaluation whatever else it lacked, as it ends a reading: no load mends it.
            Err(Stopped::Corrupt(error)) => Decision::Corrupt(error),
            // An evaluation that lacked anything is run again over what it named, whatever it went on to answer.
            Ok(_)
            | Err(
                Stopped::Refused(_)
                | Stopped::Lacking
                | Stopped::LackingIds(_)
                | Stopped::LackingDraws(_),
            ) if !rows.is_empty() => Decision::Lacks(Lacks::new(rows), loaded),
            Ok(decided) => Decision::Decided(decided.with_writes(batch.into_writes(loaded))),
            Err(Stopped::Refused(refusal)) => Decision::Refused(refusal),
            // Every row is in, and the decision needs ids its host mints: the same call comes again with them.
            Err(Stopped::LackingIds(kinds)) => {
                Decision::Lacks(Lacks::new(rows).with_ids(kinds), loaded)
            }
            // Or random bytes, more than its host gave: the same call comes again with as many.
            Err(Stopped::LackingDraws(draws)) => {
                Decision::Lacks(Lacks::new(rows).with_draws(draws), loaded)
            }
            // Stopped as lacking with no lack kept: a `Lacks` that names nothing, which a host reports as this library's bug.
            Err(Stopped::Lacking) => Decision::Lacks(Lacks::new(rows), loaded),
        }
    }

    // What the instance makes of something heard from outside the store. It reads no store and writes none, so a host runs it in the instance's queue, outside every transaction.
    pub fn prepare(&self, heard: &Heard, instance: Instance) -> Prepared {
        match heard {
            Heard::Peer(post) => post.prepare(instance),
        }
    }

    // One evaluation of a query over a slice it borrows. A read writes nothing, so it spends nothing.
    pub fn read(&self, query: &Query, loaded: &Slice) -> Reading {
        let mut reader = SliceReader::new(loaded);

        let ended = match query {
            Query::Device(device) => device.answer(&self.registry, &mut reader),
            Query::View(view) => view.answer(&self.registry, &mut reader),
            Query::Subscriptions(subscriptions) => {
                subscriptions.answer(&self.registry, &mut reader)
            }
            Query::Binding(binding) => binding.answer(&self.registry, &mut reader),
            Query::Head(head) => head.answer(&self.registry, &mut reader),
            Query::Records(records) => records.answer(&self.registry, &mut reader),
            Query::Spent(spent) => spent.answer(&self.registry, &mut reader),
            Query::RecordId(record_id) => record_id.answer(&self.registry, &mut reader),
            Query::DeviceRows(rows) => rows.answer(&self.registry, &mut reader),
            Query::Referring(referring) => referring.answer(&self.registry, &mut reader),
            Query::Room(room) => room.answer(&self.registry, &mut reader),
            Query::LastPlace(last_place) => last_place.answer(&self.registry, &mut reader),
            Query::Notices(notices) => notices.answer(&self.registry, &mut reader),
            Query::UnsentWrites(writes) => writes.answer(&self.registry, &mut reader),
            Query::QueuedCommands(commands) => commands.answer(&self.registry, &mut reader),
        };

        // A reading ends as a decision does: nothing is answered, and nothing refused, over a body it did not load.
        let rows = reader.into_lacks();
        match ended {
            Err(Stopped::Corrupt(error)) => Reading::Corrupt(error),
            Ok(_)
            | Err(
                Stopped::Refused(_)
                | Stopped::Lacking
                | Stopped::LackingIds(_)
                | Stopped::LackingDraws(_),
            ) if !rows.is_empty() => Reading::Lacks(Lacks::new(rows)),
            Ok(answer) => Reading::Answered(answer),
            Err(Stopped::Refused(refusal)) => Reading::Refused(refusal),
            Err(Stopped::LackingIds(kinds)) => Reading::Lacks(Lacks::new(rows).with_ids(kinds)),
            Err(Stopped::LackingDraws(draws)) => Reading::Lacks(Lacks::new(rows).with_draws(draws)),
            // Stopped as lacking with no lack kept: a `Lacks` that names nothing, which a host reports as this library's bug.
            Err(Stopped::Lacking) => Reading::Lacks(Lacks::new(rows)),
        }
    }
}
