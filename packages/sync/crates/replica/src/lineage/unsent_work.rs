use sync_core::json::{Object, ObjectBuilder};

use crate::lineage::kept_notices::KeptNotices;
use crate::lineage::pending_work::PendingWork;
use crate::model::counted::Counted;
use crate::model::outbox_entry::{EntryState, OutboxEntry};

// What a sign-out asks of the account that leaves: the work the server may not hold, which is kept here for the account's return or discarded. An entry it accepted is not of it, and one it was sent may have landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsentWork {
    ready: u64,
    sent: u64,
    pending: u64,
    refused: u64,
    counted: Counted,
}

impl UnsentWork {
    // The work of a replica whose holds are released: the entries nobody answered, in the order they were committed, then what its products' device rows hold, then the refused saves nobody dismissed, whose content stands nowhere else, by their notices' ids.
    pub fn new(entries: &[OutboxEntry], pending: &PendingWork, notices: &KeptNotices) -> Self {
        let in_state = |state: EntryState| {
            entries.iter().filter(move |entry| entry.state() == state).count() as u64
        };
        let unanswered = entries.iter().filter(|entry| match entry.state() {
            EntryState::Held | EntryState::Ready | EntryState::Sent => true,
            EntryState::Acked => false,
        });
        let mut refused = notices.undismissed();
        refused.sort_by(|a, b| Object::compare_keys(a, b));

        let pending: Vec<Box<str>> =
            pending.products().flat_map(|product| pending.pins(product)).collect();
        let pending_rows = pending.len() as u64;

        let counted = unanswered.map(|entry| entry.local_id().text().into());
        let counted = counted.chain(pending).chain(refused.iter().map(|id| Box::from(&**id)));
        Self {
            ready: in_state(EntryState::Ready),
            sent: in_state(EntryState::Sent),
            pending: pending_rows,
            refused: refused.len() as u64,
            counted: Counted::new(counted.collect()),
        }
    }

    // How many changes wait to be sent, those among them that were and brought no answer.
    pub fn queued(&self) -> u64 {
        self.ready + self.sent
    }

    // How many changes the server refused, that nobody dismissed.
    pub fn refused(&self) -> u64 {
        self.refused
    }

    pub fn counted(&self) -> &Counted {
        &self.counted
    }

    // The members of the corpus's answer that say the question, added to what the builder already holds of it.
    pub fn members(&self, answer: ObjectBuilder) -> ObjectBuilder {
        let answer = answer
            .count("unsent", self.counted.names().len() as u64)
            .count("ready", self.ready)
            .count("sent", self.sent)
            .json("counted", self.counted.to_json());

        let told = [("pending", self.pending), ("refused", self.refused)].into_iter();
        let told = told.filter(|(_, count)| *count > 0);
        told.fold(answer, |answer, (name, count)| answer.count(name, count))
    }
}
