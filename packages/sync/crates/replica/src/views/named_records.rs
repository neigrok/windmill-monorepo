use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::ObjectBuilder;
use sync_core::record::Record;
use sync_core::row::Row;

use crate::model::confirmed_row::ConfirmedRow;
use crate::model::references::RecordName;
use crate::queue::value::Queue;
use crate::views::view::{View, ViewKind, ViewRecord, ViewSource};

// What a product's function reads of records of a scope, under their names: each as it is drawn, as it is stored and as its row confirmed it, of one reading of the store, with what a row alone tells and whether an entry of the queue still draws the record.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedRecords {
    drawn: View,
    stored: View,
    // The confirmed rows by the name of their record: a row holds the order the server gave it and the times it received it and last changed it, which no view keeps.
    rows: BTreeMap<RecordName, ConfirmedRow>,
    // The records an entry of the queue still draws, which the next pull may confirm otherwise.
    pending: BTreeSet<RecordName>,
}

impl NamedRecords {
    pub fn new(registry: &Registry, source: ViewSource, queue: &Queue) -> Self {
        let drawn = View::new(registry, ViewKind::Drawn, &source, queue);
        let stored = View::new(registry, ViewKind::Stored, &source, queue);

        // A record is pending by the deltas the drawn view joins: of its own name, under a type the registry declares.
        let drawn_there = queue.entries().iter().flat_map(|entry| entry.drawn(source.scope()));
        let joined = drawn_there.map(|(delta, _)| delta.name()).filter(|name| {
            registry.type_decl(name.type_name()).is_some() && source.part().holds(registry, name)
        });
        let pending = joined.cloned().collect();

        let rows = source.into_rows().into_iter().map(|row| {
            let name = RecordName::new(row.type_name(), row.id().clone());
            (name, row)
        });

        Self {
            drawn,
            stored,
            rows: rows.collect(),
            pending,
        }
    }

    // The record of a name as it is drawn, and as it is stored, which leaves the held entries out.
    pub fn drawn(&self, name: &RecordName) -> Option<&Record> {
        self.drawn.record(name)
    }

    pub fn stored(&self, name: &RecordName) -> Option<&Record> {
        self.stored.record(name)
    }

    // The confirmed row of a name, before anything that is queued, with the order the server gave it and the times it received it and last changed it; its record holds the rev of each text. None where no row holds it, or under a type the registry does not declare.
    pub fn row(&self, name: &RecordName) -> Option<&Row> {
        self.rows.get(name)?.row()
    }

    // Whether an entry of the queue still draws the record of a name.
    pub fn is_pending(&self, name: &RecordName) -> bool {
        self.pending.contains(name)
    }

    // The form no step of the corpus answers: each record the reading holds, in the order of the names, as a view's record in each of its three forms. One no row confirmed has no `confirmed`, and one the held entries alone draw no `stored`. Beside them stand what its row alone tells: `seq`, `rc`, `ru`, and the `rev` of each text it holds.
    pub fn canonical(&self) -> Canonical {
        let mut reading = ObjectWriter::new();
        let mut records = reading.array("records");

        // Every record of the reading is drawn: a view starts from the rows, and what is stored leaves entries out.
        for drawn in self.drawn.records() {
            let name = drawn.name();
            let confirmed = self.rows.get(name);
            let stored = self.stored.records().binary_search_by(|record| record.name().cmp(name));

            let mut record = records.object();
            if let Some(confirmed) = confirmed {
                record.canonical("confirmed", &ViewRecord::new(confirmed).canonical());
            }
            record.canonical("drawn", &drawn.canonical());
            record.bool("pending", self.pending.contains(name));
            if let Some(row) = confirmed.and_then(ConfirmedRow::row) {
                let texts = row.record().texts();
                let revs = texts.fold(ObjectBuilder::new(), |revs, (field, text)| {
                    revs.count(field.name(), text.rev().get())
                });

                record.count("rc", row.rc().get());
                if !revs.is_empty() {
                    record.json("rev", &revs.object());
                }
                record.count("ru", row.ru().get());
                record.count("seq", row.seq().get());
            }
            if let Ok(at) = stored {
                record.canonical("stored", &self.stored.records()[at].canonical());
            }
        }
        drop(records);

        reading.finish()
    }
}
