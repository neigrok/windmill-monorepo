use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;

use crate::errors::BodyError;
use crate::journal::value::Journal;
use crate::lineage::kept_notices::KeptNotices;
use crate::model::device_row::DeviceRow;
use crate::model::notice::Notice;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// What an account's own replica takes of nobody's beside its entries, once a sign-in adds the work made signed out: every notice, the device rows of each product that was not discarded, and the journal. It leaves nothing of a person's behind for the replica that is deleted after it.
#[derive(Debug)]
pub struct Adoption {
    notices: KeptNotices,
    rows: Vec<DeviceRow>,
    journal: Journal,
}

impl Adoption {
    // What one replica gives another, as the other holds it; none where the slice lacks some of it. A device row whose key the account's replica holds is the account's: that one stands, and its product alone would say otherwise.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        from: &Handle,
        to: &Handle,
        discarded: &[&ProductName],
    ) -> Result<Option<Self>, BodyError> {
        let last_notice = Selection::first(KeySet::notices(to), 1, Direction::Descending);
        let every_row = Selection::new(KeySet::replica(Table::DeviceRow, from));
        let notices = KeptNotices::read(reader, registry, from)?;
        let last_met_at = reader.met_at(&last_notice);
        let rows = reader.select(&every_row);
        let journal = Journal::read(reader, registry, from)?;
        let (Some(notices), Some(last_met_at), Some(rows), Some(journal)) =
            (notices, last_met_at, rows, journal)
        else {
            return Ok(None);
        };

        let position = match last_met_at.first() {
            Some(last_met_at) => Notice::met_position(last_met_at)? + 1,
            None => 0,
        };

        // Each row under the key it would take there, all asked before any is judged, so one load brings what stands under them.
        let discarded: BTreeSet<&str> = discarded.iter().map(|product| product.as_str()).collect();
        let rows = rows.iter().map(|row| DeviceRow::read(row, &[], registry));
        let rows = rows.collect::<Result<Vec<DeviceRow>, BodyError>>()?.into_iter();
        let rows = rows.filter(|row| !discarded.contains(row.product()));
        let rows: Vec<(DeviceRow, Found<'_>)> = rows
            .map(|row| {
                let held = reader.find(&DeviceRow::key(to, row.product(), row.row_key()));
                (row.moved_to(to.clone()), held)
            })
            .collect();

        let mut taken = Vec::new();
        for (row, held) in rows {
            match held {
                Found::Absent => taken.push(row),
                Found::Body(_) => {}
                Found::Lacking => return Ok(None),
            }
        }

        Ok(Some(Self {
            notices: notices.moved_to(to, position),
            rows: taken,
            journal: journal.moved_to(to),
        }))
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        self.notices.offload(batch);
        for row in &self.rows {
            batch.put(row);
        }
        self.journal.offload(batch);
    }
}
