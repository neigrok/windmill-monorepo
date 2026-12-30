use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::row::Row;

use crate::model::confirmed_row::ConfirmedRow;
use crate::model::references::RecordName;
use crate::queue::value::Queue;
use crate::views::view::ViewSource;

// What a server gave of records of a scope, under their names, with what a row alone tells, and whether an entry of the queue still draws over it.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceivedRecords {
    // The confirmed rows by the name of their record: a row holds the order the server gave it and the times it received it and last changed it, which no view keeps.
    rows: BTreeMap<RecordName, ConfirmedRow>,
    // The records an entry of the queue still draws, which the next pull may confirm otherwise.
    pending: BTreeSet<RecordName>,
}

impl ReceivedRecords {
    pub fn new(registry: &Registry, source: ViewSource, queue: &Queue) -> Self {
        let pending = source.part().pending(registry, source.scope(), queue);

        let rows = source.into_rows().into_iter().map(|row| {
            let name = RecordName::new(row.type_name(), row.id().clone());
            (name, row)
        });

        Self {
            rows: rows.collect(),
            pending,
        }
    }

    // The confirmed row of a name, before anything that is queued, with the order the server gave it and the times it received it and last changed it; its record holds the rev of each text. None where no row holds it, or under a type the registry does not declare.
    pub fn row(&self, name: &RecordName) -> Option<&Row> {
        self.rows.get(name)?.row()
    }

    // The same with a row whose type the registry does not declare.
    pub fn confirmed(&self, name: &RecordName) -> Option<&ConfirmedRow> {
        self.rows.get(name)
    }

    // Whether an entry of the queue still draws the record of a name.
    pub fn is_pending(&self, name: &RecordName) -> bool {
        self.pending.contains(name)
    }
}
