use std::collections::BTreeSet;

use sync_core::declarations::products::ProductDecl;
use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;

use crate::lineage::pending_work::PendingWork;
use crate::lineage::signed_out_work::SignedOutWork;
use crate::model::outbox_entry::{EntryState, LocalId, OutboxEntry};

// All the work nobody's replica offers a sign-in: its queue, once every hold in it has ended, for Undo does not survive a sign-in, and what its device rows hold.
#[derive(Debug)]
pub struct OfferedWork {
    entries: Vec<OutboxEntry>,
    held: Vec<LocalId>,
    pending: PendingWork,
}

impl OfferedWork {
    // Of the queue as it stands, in the order it was committed.
    pub fn new(queued: &[OutboxEntry], pending: PendingWork) -> Self {
        let held = queued.iter().filter(|entry| entry.state() == EntryState::Held);
        Self {
            held: held.map(|entry| entry.local_id().clone()).collect(),
            entries: queued.iter().map(|entry| entry.clone().released()).collect(),
            pending,
        }
    }

    // The queue as the ended holds leave it, in the order it was committed.
    pub fn entries(&self) -> &[OutboxEntry] {
        &self.entries
    }

    // The entries whose hold ends.
    pub fn held(&self) -> &[LocalId] {
        &self.held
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
