use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::ScopeRef;
use sync_core::stamp::Stamp;
use sync_core::versions::Slot;

use crate::model::intent::RecordDelta;
use crate::model::outbox_entry::{DeltaPlace, EndedEntry, EntryState, IntentEvent, OutboxEntry};
use crate::model::references::RecordName;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::selection::KeySet;

// The entries of one replica that the sender works on, as it leaves them so far: each by its place in the order they were committed, with the form the store holds of each it changed. What it writes and what it moves are read from the two. Entries may join it later, as a step names more of the queue: one it holds or ended already stands as it was left.
#[derive(Debug, Default)]
pub struct Outbox {
    entries: BTreeMap<u64, OutboxEntry>,
    stored: BTreeMap<u64, OutboxEntry>,
    ended: Vec<EndedEntry>,
}

impl Outbox {
    pub fn new(queue: &Queue) -> Self {
        let mut outbox = Self::default();
        outbox.join(queue);
        outbox
    }

    // The entries a later reading of the store met, beside those it holds, and whether any of them is new to it.
    pub fn join(&mut self, queue: &Queue) -> bool {
        let known = self.entries.len();
        for entry in queue.entries() {
            let order = entry.commit_order();
            if !self.stored.contains_key(&order) {
                self.entries.entry(order).or_insert_with(|| entry.clone());
            }
        }

        self.entries.len() > known
    }

    // The entries as they stand, in the order they were committed.
    pub fn entries(&self) -> Vec<&OutboxEntry> {
        self.entries.values().collect()
    }

    // The places of the entries in a state, in their order.
    pub fn places(&self, states: &[EntryState]) -> Vec<u64> {
        let standing = self.entries.values().filter(|entry| states.contains(&entry.state()));
        standing.map(OutboxEntry::commit_order).collect()
    }

    // The entry at a place in the order; none once it left the queue.
    pub fn entry(&self, order: u64) -> Option<&OutboxEntry> {
        self.entries.get(&order)
    }

    // The entry sent under a number. One that was acked under an earlier replica id keeps its old number until it settles, and is never the one a result answers.
    pub fn sent_at(&self, n: u64) -> Option<&OutboxEntry> {
        let mut sent = self.entries.values().filter(|entry| match entry.state() {
            EntryState::Sent => true,
            EntryState::Held | EntryState::Ready | EntryState::Acked => false,
        });
        sent.find(|entry| entry.n() == Some(n))
    }

    // The sent entries by their numbers.
    pub fn sent(&self) -> Vec<&OutboxEntry> {
        let mut sent: Vec<&OutboxEntry> =
            self.entries.values().filter(|entry| entry.state() == EntryState::Sent).collect();
        sent.sort_by_key(|entry| entry.n());
        sent
    }

    // An entry as a step leaves it, in its own place. One that stands as it did is no change.
    pub fn put(&mut self, entry: OutboxEntry) {
        let order = entry.commit_order();
        let Some(held) = self.entries.get(&order) else {
            return;
        };
        if *held == entry {
            return;
        }

        self.stored.entry(order).or_insert_with(|| held.clone());
        self.entries.insert(order, entry);
    }

    // An entry leaves the queue as an event ends it, and is answered as it stood. None where the intent machine has no end for the event there.
    pub fn end(&mut self, order: u64, event: IntentEvent) -> Option<OutboxEntry> {
        let ended = self.entries.get(&order)?.ended(event)?;
        let entry = self.entries.remove(&order)?;

        self.stored.entry(order).or_insert_with(|| entry.clone());
        self.ended.push(ended);
        Some(entry)
    }

    // An entry with another delta at one of its places.
    pub fn put_delta(&mut self, order: u64, place: DeltaPlace, delta: RecordDelta) {
        if let Some(entry) = self.entries.get(&order).cloned() {
            self.put(entry.with_delta(place, delta));
        }
    }

    // A slot an entry wrote takes another stamp, and what carries it there follows in the entries after it: a birth takes its record's life with it, a later delta that carries the birth or the life as it was takes the new one, and a guard on a field holds to the stamp the field has now. `followers` are the entries that may carry it.
    pub fn restamp(
        &mut self,
        order: u64,
        place: DeltaPlace,
        slot: &Slot,
        to: Stamp,
        followers: &Followers,
    ) {
        let Some(entry) = self.entries.get(&order) else {
            return;
        };
        let Some((scope, delta)) = entry.delta(place) else {
            return;
        };
        let Some(from) = delta.stamp(slot).filter(|from| *from != to) else {
            return;
        };

        let scope = scope.clone();
        let name = delta.name().clone();
        let births = *slot == Slot::Life && delta.creates();
        let queued_only = entry.is_scoped();
        let moved = delta.clone().restamped(slot, to);
        let moved = match births {
            true => moved.restamped(&Slot::Born, to),
            false => moved,
        };
        self.put(entry.clone().with_delta(place, moved));

        let moved = MovedSlot {
            scope,
            name,
            slot: slot.clone(),
            births,
            queued_only,
            from,
            to,
        };
        self.follow(order, &moved, followers);
    }

    // What the entries after one carry of a slot follows it from one stamp to another.
    pub fn follow(&mut self, order: u64, moved: &MovedSlot, followers: &Followers) {
        let MovedSlot {
            scope,
            name,
            slot,
            births,
            queued_only,
            from,
            to,
        } = moved;
        for later in followers.after(order, scope, name) {
            let Some(entry) = self.entries.get(&later) else {
                continue;
            };
            if *queued_only && entry.state() == EntryState::Sent {
                continue;
            }

            let moved = match slot {
                Slot::Born | Slot::Life => {
                    let carrying = entry.placed_effects().into_iter();
                    let carrying =
                        carrying.filter(|(_, held, delta)| *held == scope && delta.name() == name);
                    let carrying = carrying.map(|(place, _, delta)| {
                        let carries = |slot: &Slot| delta.stamp(slot) == Some(*from);
                        let born = *births && carries(&Slot::Born);
                        let delta = match carries(&Slot::Life) {
                            true => delta.clone().restamped(&Slot::Life, *to),
                            false => delta.clone(),
                        };
                        let delta = match born {
                            true => delta.restamped(&Slot::Born, *to),
                            false => delta,
                        };
                        (place, delta)
                    });
                    let carrying: Vec<_> = carrying.collect();
                    let entry = entry.clone();
                    carrying.into_iter().fold(entry, |entry, (place, delta)| {
                        entry.with_delta(place, delta)
                    })
                }
                Slot::Field(field) if entry.intent().scope() == scope => {
                    entry.clone().with_guards_moved(name, field, *from, *to)
                }
                Slot::Field(_) | Slot::Text(_) => continue,
            };
            self.put(moved);
        }
    }

    // The entries that left the queue, in the order they ended.
    pub fn ended(&self) -> &[EndedEntry] {
        &self.ended
    }

    // The entries that stand in the queue changed.
    pub fn changed(&self) -> Vec<&OutboxEntry> {
        self.stored.keys().filter_map(|order| self.entries.get(order)).collect()
    }

    // Each record that may be drawn as it was not, in its scope: of an entry that left the queue, or whose content or whose cover changed, everything it wrote and predicted, before and now.
    pub fn moved(&self) -> Vec<(ScopeRef, RecordName)> {
        let mut moved = Vec::new();
        for (order, stored) in &self.stored {
            let now = self.entries.get(order);
            if now.is_some_and(|now| now.draws_as(stored)) {
                continue;
            }

            for entry in [Some(stored), now].into_iter().flatten() {
                let effects = entry.effects().into_iter();
                moved.extend(effects.map(|(scope, delta)| (scope.clone(), delta.name().clone())));
            }
        }

        moved
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        let gone = self.stored.iter().filter(|(order, _)| !self.entries.contains_key(order));
        let gone: BTreeSet<_> = gone.flat_map(|(_, entry)| entry.keys()).collect();
        if !gone.is_empty() {
            batch.delete(KeySet::keys(gone));
        }

        for entry in self.changed() {
            batch.put(entry);
        }
    }
}

// A slot of a record that took another stamp: which it is, in its scope, from which stamp to which, whether the record is born with it, and whether what was sent stands, as it does where the slot is a scoped command's.
#[derive(Clone, Debug)]
pub struct MovedSlot {
    pub scope: ScopeRef,
    pub name: RecordName,
    pub slot: Slot,
    pub births: bool,
    pub queued_only: bool,
    pub from: Stamp,
    pub to: Stamp,
}

// Which entries carry something of a record in a scope, by their places in the order: those that may follow a slot of it to another stamp. A recovery restamps a whole queue, so it asks this once and not the queue for each slot.
#[derive(Debug, Default)]
pub struct Followers(BTreeMap<(ScopeRef, RecordName), BTreeSet<u64>>);

impl Followers {
    // Every entry of these states, by what it wrote, predicted and guards.
    pub fn new(outbox: &Outbox, states: &[EntryState]) -> Self {
        let mut carrying: BTreeMap<(ScopeRef, RecordName), BTreeSet<u64>> = BTreeMap::new();
        for order in outbox.places(states) {
            let Some(entry) = outbox.entry(order) else {
                continue;
            };

            let written = entry.effects().into_iter();
            let written = written.map(|(scope, delta)| (scope.clone(), delta.name().clone()));
            let guards = entry.intent().guards().iter();
            let guarded =
                guards.map(|guard| (entry.intent().scope().clone(), guard.name().clone()));
            for named in written.chain(guarded) {
                carrying.entry(named).or_default().insert(order);
            }
        }

        Self(carrying)
    }

    fn after(&self, order: u64, scope: &ScopeRef, name: &RecordName) -> Vec<u64> {
        let carrying = self.0.get(&(scope.clone(), name.clone())).into_iter().flatten();
        carrying.copied().filter(|later| *later > order).collect()
    }
}
