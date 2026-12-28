use std::collections::BTreeSet;

use sync_core::declarations::products::ProductDecl;
use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;

use crate::errors::Stopped;
use crate::hooks::questions::AskedHooks;
use crate::lineage::pending_work::PendingWork;
use crate::lineage::signed_out_work::SignedOutWork;
use crate::model::outbox_entry::{EntryState, OutboxEntry};
use crate::outcome::StoreChange;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::key::{Handle, Table};
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// All the work nobody's replica offers a sign-in: its queue, once every hold in it has ended, for Undo does not survive a sign-in, and what its device rows hold.
#[derive(Debug)]
pub struct OfferedWork {
    entries: Vec<OutboxEntry>,
    released: StoreChange,
    pending: PendingWork,
}

impl OfferedWork {
    // None where a slice lacks the queue.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        hooks: AskedHooks<'_>,
        anon: &Handle,
    ) -> Result<Option<Self>, Stopped> {
        let queued = [KeySet::replica(Table::OutboxEntry, anon)];
        let Some(queued) = Queue::read(reader, registry, &queued, &Ending::none())? else {
            return Ok(None);
        };

        let held = queued.entries().iter().filter(|entry| entry.state() == EntryState::Held);
        let released = held.fold(StoreChange::new(), |change, entry| {
            change.with_entry(entry.local_id())
        });
        let entries = queued.entries().iter().map(|entry| entry.clone().released());

        Ok(Some(Self {
            entries: entries.collect(),
            released,
            pending: PendingWork::read(reader, registry, hooks, anon)?,
        }))
    }

    // The queue as the ended holds leave it, in the order it was committed.
    pub fn entries(&self) -> &[OutboxEntry] {
        &self.entries
    }

    // What the holds that ended move.
    pub fn released(&self) -> &StoreChange {
        &self.released
    }

    pub fn pending(&self) -> &PendingWork {
        &self.pending
    }

    // One question for each product the account holds records of and work was made in, in the order of their names.
    pub fn questions(
        &self,
        registry: &Registry,
        holds_records: &BTreeSet<ProductName>,
    ) -> Vec<SignedOutWork> {
        let products = registry.products().iter().map(ProductDecl::name);
        let asked = products.filter(|product| holds_records.contains(product));
        let work = asked.filter_map(|product| {
            SignedOutWork::new(registry, product, &self.entries, &self.pending)
        });
        work.collect()
    }
}
