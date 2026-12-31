use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;

use crate::errors::{BodyError, Refusal, Stopped};
use crate::hooks::questions::{AskedHooks, Hook, MetRows};
use crate::journal::value::Journal;
use crate::lineage::kept_notices::KeptNotices;
use crate::lineage::pending_work::PendingWork;
use crate::model::device_row::DeviceRow;
use crate::model::notice::Notice;
use crate::model::outbox_entry::OutboxEntry;
use crate::model::undo::WrittenRecords;
use crate::model::unread::Unread;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Key, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// The work made signed out that a sign-in adds, as nobody's replica holds it once what is discarded is out of its entries and its journal.
#[derive(Debug)]
pub struct AddedWork<'w> {
    from: &'w Handle,
    entries: Vec<OutboxEntry>,
    journal: Journal,
    pending: &'w PendingWork,
    discarded: &'w [&'w ProductName],
}

impl<'w> AddedWork<'w> {
    pub fn new(
        from: &'w Handle,
        entries: Vec<OutboxEntry>,
        journal: Journal,
        pending: &'w PendingWork,
        discarded: &'w [&'w ProductName],
    ) -> Self {
        Self {
            from,
            entries,
            journal,
            pending,
            discarded,
        }
    }
}

// What an account's own replica takes of nobody's once a sign-in adds the work made signed out: the entries, behind those the account left there, every notice, the device rows of each product that was not discarded, as its product merges them where it does, and the journal. It leaves nothing of a person's behind for the replica that is deleted after it.
#[derive(Debug)]
pub struct Adoption {
    entries: Vec<OutboxEntry>,
    notices: KeptNotices,
    rows: Vec<DeviceRow>,
    // Rows whose bytes are no value, which move as they are stored.
    unread_rows: Vec<Unread>,
    // The account's own rows that its product merged into others.
    merged_away: BTreeSet<Key>,
    journal: Journal,
}

impl Adoption {
    // What one replica gives another, as the other holds it. Rows that meet are their product's to merge, those of the kinds its hook reads. Of any other the account's stands under a key both hold, but never over work: where that differs nothing is adopted. A row whose bytes are no value gives way to one that has a value, and moves as it is where nothing stands under its key.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        hooks: AskedHooks<'_>,
        added: AddedWork<'_>,
        to: &Handle,
        left: &[OutboxEntry],
    ) -> Result<Self, Stopped> {
        let AddedWork {
            from,
            entries,
            journal,
            pending,
            discarded,
        } = added;

        let last_notice = Selection::first(KeySet::notices(to), 1, Direction::Descending);
        let every_row = Selection::new(KeySet::replica(Table::DeviceRow, from));
        let notices = KeptNotices::read(reader, registry, from)?;
        let last_met_at = reader.met_at(&last_notice);
        let rows = reader.select(&every_row);
        let own_journal = Journal::read(reader, registry, to)?;
        let incoming = hooks.hooks().rows(Hook::AdoptedRows, reader, registry, from)?;
        let kept = hooks.hooks().rows(Hook::AdoptedRows, reader, registry, to)?;
        let (Some(notices), Some(last_met_at), Some(rows), Some(own_journal)) =
            (notices, last_met_at, rows, own_journal)
        else {
            return Err(Stopped::Lacking);
        };
        let (Some(incoming), Some(mut kept)) = (incoming, kept) else {
            return Err(Stopped::Lacking);
        };

        let position = match last_met_at.first() {
            Some(last_met_at) => Notice::met_position(last_met_at)? + 1,
            None => 0,
        };

        let discards = |product: &str| discarded.iter().any(|named| named.as_str() == product);
        let mut legible = Vec::new();
        let mut unread = Vec::new();
        for body in rows {
            match DeviceRow::read(body, &[], registry) {
                Ok(row) => legible.push(row),
                Err(error) => {
                    let row = Unread::kept(body, error)?;
                    let product = row.key().text(1, "a product").map_err(BodyError::from)?;
                    if !discards(&product) {
                        unread.push(row.moved_to(to));
                    }
                }
            }
        }
        let rows = legible
            .into_iter()
            .filter(|row| !discards(row.product()))
            .filter(|row| !hooks.hooks().reads(Hook::AdoptedRows, row));

        // Each row its product does not merge under the key it would take there, all asked before any is judged, so one load brings what stands under them.
        let rows: Vec<(DeviceRow, Found<'_>)> = rows
            .map(|row| {
                let held = reader.find(&DeviceRow::key(to, row.product(), row.row_key()));
                (row.moved_to(to.clone()), held)
            })
            .collect();
        let unread: Vec<(Unread, Found<'_>)> = unread
            .into_iter()
            .map(|row| {
                let held = reader.find(row.key());
                (row, held)
            })
            .collect();
        let mut taken = Vec::new();
        for (row, held) in rows {
            match held {
                Found::Absent => taken.push(row),
                Found::Body(held) => {
                    let Some(held) = DeviceRow::legible(held, registry)? else {
                        taken.push(row);
                        continue;
                    };
                    let is_work = pending.holds(row.product(), row.row_key());
                    if is_work && held.value() != row.value() {
                        return Err(Stopped::Refused(Refusal::DeviceRowsDiffer));
                    }
                }
                Found::Lacking => return Err(Stopped::Lacking),
            }
        }
        let mut unread_rows = Vec::new();
        for (row, held) in unread {
            match held {
                Found::Absent => unread_rows.push(row),
                Found::Body(_) => {}
                Found::Lacking => return Err(Stopped::Lacking),
            }
        }

        // The rows a product merges, each product that brings some asked once and of both sides whole.
        let brought = incoming.into_iter().filter(|(product, _)| !discarded.contains(&product));
        let met = brought.map(|(product, incoming)| {
            let kept = kept.remove(&product).unwrap_or_default();
            (product, MetRows::new(incoming, kept))
        });
        let met: BTreeMap<ProductName, MetRows> = met.collect();
        taken.extend(hooks.adopted_rows(registry, to, &met)?);

        let kept = met.iter().flat_map(|(product, met)| {
            let row_keys = met.kept().rows().keys();
            row_keys.map(|row_key| DeviceRow::key(to, product.as_str(), row_key))
        });
        let mut merged_away: BTreeSet<Key> = kept.collect();
        for row in &taken {
            merged_away.remove(&DeviceRow::key(to, row.product(), row.row_key()));
        }

        // The acts that join never read what the account's own replica wrote, which reaches the server before them.
        let wrote = left.iter().flat_map(|entry| entry.effects());
        let wrote = wrote.fold(WrittenRecords::default(), |wrote, (scope, delta)| {
            wrote.with_record(scope, delta.name().clone())
        });
        let wrote = own_journal.accepted_records(wrote);
        let last_order = left.last().map_or(0, OutboxEntry::commit_order);
        let entries = (last_order + 1..).zip(entries).map(|(order, entry)| {
            journal.joining(registry, &wrote, entry).moved_to(to.clone(), order)
        });

        Ok(Self {
            entries: entries.collect(),
            notices: notices.moved_to(to, position),
            rows: taken,
            unread_rows,
            merged_away,
            journal: journal.giving_up(&wrote).moved_to(to),
        })
    }

    // The entries as the account's replica queues them, which its sign-in puts beside those that stood there.
    pub fn entries(&self) -> &[OutboxEntry] {
        &self.entries
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        self.notices.offload(batch);

        // A row its product merged into the same key is put after, and stands in its place.
        for row in &self.unread_rows {
            batch.put(row);
        }
        for row in &self.rows {
            batch.put(row);
        }
        batch.delete(KeySet::keys(self.merged_away.clone()));
        self.journal.offload(batch);
    }
}
