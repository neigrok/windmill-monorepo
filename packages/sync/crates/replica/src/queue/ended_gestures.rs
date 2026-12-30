use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ScopeRef};

use crate::errors::{Malformed, MalformedReason};
use crate::model::outbox_entry::{EndedEntry, IntentEvent, OutboxEntry};
use crate::model::references::RecordName;
use crate::queue::dependents::Fold;
use crate::queue::value::Queue;
use crate::store::key::{Handle, Table};
use crate::store::selection::KeySet;

// The gestures a commit ends itself before it is diffed, as the law's step on supersede and retire has them, over the entries a queue holds of one replica. A retire ends each held gesture of the scope every entry of which only removes records it names. A supersede ends each gesture it names, which the replica holds whole in the scope and unsent. They are what the commit's ending starts from.
#[derive(Debug)]
pub struct EndedGestures {
    retired: Vec<GestureId>,
    superseded: Vec<GestureId>,
    sources: Vec<EndedEntry>,
    ranges: Vec<KeySet>,
}

impl EndedGestures {
    // The gestures that a retire of `retired` and a supersede of `superseded` end in a scope, as far as the queue was read. A gesture that may retire is judged by the entries read of it, so it stands only once the queue was read by every one of the ranges this names. A superseded gesture is read whole by its id from the first, and one the queue does not bear makes the commit malformed.
    pub fn new(
        registry: &Registry,
        handle: &Handle,
        scope: &ScopeRef,
        queue: &Queue,
        retired: &BTreeSet<RecordName>,
        superseded: &[GestureId],
    ) -> Result<Self, Malformed> {
        let own: Vec<&OutboxEntry> =
            queue.entries().iter().filter(|entry| entry.handle() == handle).collect();

        // The gestures the queue holds entries of, each once, in the order their first entries were committed.
        let mut gestures: Vec<&GestureId> = Vec::new();
        for entry in &own {
            let gesture = entry.local_id().gesture();
            if !gestures.contains(&gesture) {
                gestures.push(gesture);
            }
        }

        // The retiring ones in that order, each with its entries in the order they were committed.
        let mut retiring = Vec::new();
        let mut sources = Vec::new();
        for gesture in &gestures {
            let whole = own.iter().filter(|entry| entry.local_id().gesture() == *gesture);
            let ends = whole.map(|entry| entry.retired(registry, scope, retired));
            if let Some(ends) = ends.collect::<Option<Vec<EndedEntry>>>() {
                retiring.push((*gesture).clone());
                sources.extend(ends);
            }
        }
        let ranges = retiring.iter().map(|gesture| KeySet::gesture(Table::OutboxEntry, gesture));
        let ranges: Vec<KeySet> = ranges.collect();

        // The superseded entries in the order they were committed. A gesture named that holds no entry here, or an entry of another scope, or one that is not unsent, is no gesture a commit replaces: a reader offers a product the unsent ones by the same test.
        let unknown = superseded.iter().any(|gesture| !gestures.contains(&gesture));
        let named = own.iter().filter(|entry| superseded.contains(entry.local_id().gesture()));
        let replaced = named.map(|entry| {
            let replaceable = entry.intent().scope() == scope && entry.is_unsent();
            entry.ended(IntentEvent::SilentFold).filter(|_| replaceable)
        });
        let (false, Some(replaced)) = (unknown, replaced.collect::<Option<Vec<EndedEntry>>>())
        else {
            return Err(Malformed::new(MalformedReason::SupersedeGesture));
        };

        // An entry that is retired and superseded ends once, by the retire, and its gesture is answered as both.
        let mut superseding = Vec::new();
        for end in replaced {
            let gesture = end.local_id().gesture();
            if !superseding.contains(gesture) {
                superseding.push(gesture.clone());
            }

            if !retiring.contains(gesture) {
                sources.push(end);
            }
        }

        Ok(Self {
            retired: retiring,
            superseded: superseding,
            sources,
            ranges,
        })
    }

    // The gestures the retire ended, by their ids, in the order they were committed.
    pub fn retired(&self) -> &[GestureId] {
        &self.retired
    }

    // The gestures the supersede ended, by their ids, in the order they were committed.
    pub fn superseded(&self) -> &[GestureId] {
        &self.superseded
    }

    // The entries that end, each as its event ends it: the retired ones, then the superseded ones.
    pub fn sources(&self) -> &[EndedEntry] {
        &self.sources
    }

    // How what depends on them is folded: as a replacement where any gesture is superseded, and as what was taken back otherwise.
    pub fn fold(&self) -> Fold {
        match self.superseded.is_empty() {
            true => Fold::TakenBack,
            false => Fold::Replaced,
        }
    }

    // Where the queue holds the rest of each gesture that may retire: every entry of it, by its gesture's id.
    pub fn ranges(&self) -> &[KeySet] {
        &self.ranges
    }
}
