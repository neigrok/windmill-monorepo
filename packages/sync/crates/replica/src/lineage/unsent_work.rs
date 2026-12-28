use std::iter;

use sync_core::json::{Object, ObjectBuilder};

use crate::lineage::counted::Counted;
use crate::lineage::kept_notices::KeptNotices;
use crate::model::outbox_entry::{EntryState, OutboxEntry};

// What a sign-out asks of the account that leaves: the work the server may not hold, which is kept here for the account's return or discarded. An entry it accepted is not of it, and one it was sent may have landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsentWork {
    ready: u64,
    sent: u64,
    refused: u64,
    counted: Counted,
}

impl UnsentWork {
    // The work of a replica whose holds are released: the entries nobody answered, in the order they were committed, then the refused saves nobody dismissed, whose content stands nowhere else, by their notices' ids.
    pub fn new(entries: &[OutboxEntry], notices: &KeptNotices) -> Self {
        let in_state = |state: EntryState| {
            entries.iter().filter(move |entry| entry.state() == state).count() as u64
        };
        let unanswered = entries.iter().filter(|entry| match entry.state() {
            EntryState::Held | EntryState::Ready | EntryState::Sent => true,
            EntryState::Acked => false,
        });
        let mut refused = notices.undismissed();
        refused.sort_by(|a, b| Object::compare_keys(a, b));

        let counted = unanswered.map(|entry| entry.local_id().text().into());
        let counted = counted.chain(refused.iter().map(|id| Box::from(*id)));
        Self {
            ready: in_state(EntryState::Ready),
            sent: in_state(EntryState::Sent),
            refused: refused.len() as u64,
            counted: Counted::new(counted.collect()),
        }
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

        let refused = iter::once(self.refused).filter(|refused| *refused > 0);
        refused.fold(answer, |answer, refused| answer.count("refused", refused))
    }
}
