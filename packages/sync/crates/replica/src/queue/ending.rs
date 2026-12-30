use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ScopeRef};

use crate::errors::{BodyError, BodyFault};
use crate::model::outbox_entry::{EndedEntry, IntentEvent, OutboxEntry};
use crate::model::references::RecordName;
use crate::queue::dependents::{Dependents, Fold};
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Key, Table};
use crate::store::selection::KeySet;

// What a decision ends of a replica's queue, planned before anything is written and before any other reading of the queue, which is through it: the entries it ends itself and the law's silent fold of what depends on them, in which each later entry loses its dependent part with no notice and one left empty ends too. It is a value: what ended, what is left changed, the records no longer drawn as they were and the inverse requests whose slots ended are read from it, and it writes itself last.
#[derive(Debug, Default)]
pub struct Ending {
    ended: Vec<EndedEntry>,
    ended_keys: BTreeSet<Key>,
    folded: Vec<OutboxEntry>,
    moved: Vec<(ScopeRef, RecordName)>,
    inverse_requests: BTreeSet<GestureId>,
    ranges: BTreeSet<KeySet>,
}

impl Ending {
    // The ending of nothing: what a decision that ends no entry, and every query, reads the queue through.
    pub fn none() -> Self {
        Self::default()
    }

    // The ending of `sources`, each as its event ends it, over the entries a queue holds of one replica: the sources, and what depends on them as far as it was read. One pass in the order they were committed: a source gives up everything it wrote and predicted, and each later entry is held to what went before it.
    pub fn new(
        registry: &Registry,
        handle: &Handle,
        queue: &Queue,
        sources: &[EndedEntry],
        fold: Fold,
    ) -> Result<Self, BodyError> {
        let mut dependents = Dependents::new(handle.clone());
        let mut emptied = Vec::new();
        let mut ended_keys = BTreeSet::new();
        let mut folded = Vec::new();
        let mut moved = Vec::new();
        let mut inverse_requests = BTreeSet::new();

        for entry in queue.entries().iter().filter(|entry| entry.handle() == handle) {
            if sources.iter().any(|source| source.local_id() == entry.local_id()) {
                dependents.absorb_entry(registry, entry);

                let effects = entry.effects().into_iter();
                moved.extend(effects.map(|(scope, delta)| (scope.clone(), delta.name().clone())));
                ended_keys.extend(entry.keys());
                inverse_requests.extend(entry.inverse_of().map(GestureId::new));
                continue;
            }

            let part = dependents.part(registry, entry, fold);
            if part.is_none() {
                continue;
            }

            // The sender numbers no entry that depends on a held one, so a silent fold meets none that was sent: one that was is a queue no build wrote.
            let Some(end) = entry.ended(IntentEvent::SilentFold) else {
                let fault = BodyFault::NotA {
                    member: "state",
                    expected: "held or ready, in an entry that depends on one a fold ends",
                };
                return Err(BodyError::new(Table::OutboxEntry, fault));
            };
            dependents.absorb_part(registry, entry, &part);

            let scope = entry.intent().scope();
            let written = entry.intent().written().iter().enumerate();
            let removed = written.filter(|(place, _)| part.deltas().contains(place));
            moved.extend(removed.map(|(_, delta)| (scope.clone(), delta.name().clone())));
            if part.cmd() {
                let predicted = entry.predicted().into_iter();
                moved.extend(predicted.map(|(scope, delta)| (scope.clone(), delta.name().clone())));
            }

            let left = entry.clone().without(&part);
            if left.is_empty(registry) {
                emptied.push(end);
                ended_keys.extend(entry.keys());
                inverse_requests.extend(entry.inverse_of().map(GestureId::new));
            } else {
                folded.push(left);
            }
        }

        Ok(Self {
            ended: sources.iter().cloned().chain(emptied).collect(),
            ended_keys,
            folded,
            moved,
            inverse_requests,
            ranges: dependents.ranges(),
        })
    }

    // The entries that left the outbox: those the decision ended, in the order it named them, then each the fold left empty, in the order they were committed.
    pub fn ended(&self) -> &[EndedEntry] {
        &self.ended
    }

    // The entries the fold changed and left queued, as they now stand.
    pub fn folded(&self) -> &[OutboxEntry] {
        &self.folded
    }

    // Whether a body of the queue, by its key, is of an entry that left the outbox.
    pub fn ends(&self, half: &Key) -> bool {
        self.ended_keys.contains(half)
    }

    // An entry of the queue as the ending leaves it: none of one that left the outbox, what the fold left of one it changed, and any other as it was read.
    pub fn left(&self, entry: OutboxEntry) -> Option<OutboxEntry> {
        if entry.keys().iter().any(|half| self.ends(half)) {
            return None;
        }

        let same = |folded: &&OutboxEntry| {
            folded.handle() == entry.handle() && folded.local_id() == entry.local_id()
        };
        match self.folded.iter().find(same) {
            Some(folded) => Some(folded.clone()),
            None => Some(entry),
        }
    }

    // Each record a delta that went had written or predicted, in its scope: what is no longer drawn as it was.
    pub fn moved(&self) -> &[(ScopeRef, RecordName)] {
        &self.moved
    }

    // The inverse requests whose slots the ended entries were, by their ids.
    pub fn inverse_requests(&self) -> &BTreeSet<GestureId> {
        &self.inverse_requests
    }

    // Where the queue holds what may depend on what went. An ending planned over a queue that was read by every one of these found every dependent there is.
    pub fn ranges(&self) -> &BTreeSet<KeySet> {
        &self.ranges
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        if !self.ended_keys.is_empty() {
            batch.delete(KeySet::keys(self.ended_keys.clone()));
        }
        for entry in &self.folded {
            batch.put(entry);
        }
    }
}
