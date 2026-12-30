use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::stamp::Stamp;
use sync_core::versions::Slot;

use crate::model::outbox_entry::{EntryState, OutboxEntry};
use crate::model::references::RecordName;
use crate::queue::dependents::{Dependents, Fold};
use crate::queue::outbox::Outbox;
use crate::store::key::Handle;

// The ready entries that wait behind others and are passed over by a push: those that depend on a held entry, on one held back itself or on an orphan whose result is still to come, those that carry the birth a joined prediction only guessed, and those that touch a record an earlier one of them touches, which would overtake it.
#[derive(Debug)]
pub struct HeldBack(BTreeSet<u64>);

impl HeldBack {
    // One pass in the order they were committed, as each is held to what stands before it. `guessed` are the births of joined predictions no pull has covered yet.
    pub fn new(
        registry: &Registry,
        handle: &Handle,
        outbox: &Outbox,
        guessed: &BTreeSet<(ScopeRef, RecordName, Stamp)>,
    ) -> Self {
        let mut sources = Dependents::new(handle.clone());
        let mut touched: BTreeSet<(ScopeRef, RecordName)> = BTreeSet::new();
        let mut held_back = BTreeSet::new();

        for entry in outbox.entries() {
            let waits = match entry.state() {
                EntryState::Ready => {
                    let records = Self::records(entry);
                    let carries_guessed = entry.effects().iter().any(|(scope, delta)| {
                        let stamps = [Slot::Born, Slot::Life].into_iter();
                        let mut stamps = stamps.filter_map(|slot| delta.stamp(&slot));
                        !guessed.is_empty()
                            && stamps.any(|stamp| {
                                let named = ((*scope).clone(), delta.name().clone(), stamp);
                                guessed.contains(&named)
                            })
                    });
                    let waits = carries_guessed
                        || records.iter().any(|record| touched.contains(record))
                        || !sources.part(registry, entry, Fold::TakenBack).is_none();

                    if waits {
                        touched.extend(records);
                        held_back.insert(entry.commit_order());
                    }
                    waits || entry.orphan_of().is_some()
                }
                EntryState::Held => true,
                EntryState::Sent => entry.orphan_of().is_some(),
                EntryState::Acked => false,
            };

            if waits {
                sources.absorb_entry(registry, entry);
            }
        }

        Self(held_back)
    }

    // Every record an entry writes, predicts or guards, each in its scope.
    fn records(entry: &OutboxEntry) -> Vec<(ScopeRef, RecordName)> {
        let written = entry.effects().into_iter();
        let written = written.map(|(scope, delta)| (scope.clone(), delta.name().clone()));
        let guards = entry.intent().guards().iter();
        let guarded = guards.map(|guard| (entry.intent().scope().clone(), guard.name().clone()));
        written.chain(guarded).collect()
    }

    pub fn holds(&self, order: u64) -> bool {
        self.0.contains(&order)
    }
}
