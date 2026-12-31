use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::record::Register;
use sync_core::stamp::Stamp;
use sync_core::versions::Slot;

use crate::errors::Stopped;
use crate::followed::scopes::Followed;
use crate::model::cursor_rec::CursorRec;
use crate::model::intent::{RecordDelta, ScopedPrediction};
use crate::model::outbox_entry::{DeltaPlace, EntryState, IntentEvent, OutboxEntry};
use crate::model::references::RecordName;
use crate::model::scope_records::KnownKind;
use crate::queue::ending::Ending;
use crate::queue::outbox::Outbox;
use crate::queue::value::Queue;
use crate::store::key::Handle;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// What the server took of a person's, and what the device has read of the server since: an entry it accepted leaves the queue once the rows that hold what it wrote are in. The one place an entry ends taken.
#[derive(Debug)]
pub struct Covering<'a, 'r> {
    registry: &'r Registry,
    handle: Handle,
    epoch: Option<Box<str>>,
    outbox: &'a mut Outbox,
    followed: &'a mut Followed<'r>,
}

// How far the entries a cursor covers were let go of in one turn: all of them, or up to an entry, after which there may be more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettledThrough {
    All,
    Entry(u64),
}

impl<'a, 'r> Covering<'a, 'r> {
    pub fn new(
        registry: &'r Registry,
        epoch: Option<&str>,
        outbox: &'a mut Outbox,
        followed: &'a mut Followed<'r>,
    ) -> Self {
        Self {
            registry,
            handle: followed.handle().clone(),
            epoch: epoch.map(Box::from),
            outbox,
            followed,
        }
    }

    // An acked entry ends at once where the cursor of its scope, or of each scope its command predicted in, already covers what the server answered of it.
    pub(crate) fn settle_if_covered(
        &mut self,
        reader: &mut SliceReader<'_>,
        order: u64,
    ) -> Result<(), Stopped> {
        if self.is_covered(reader, order)? {
            self.outbox.end(order, IntentEvent::Resolve);
        }
        Ok(())
    }

    // Whether the rows of every scope an answered entry wrote are in. Each prediction of a command is covered by its own scope, and stays so whatever becomes of the others; a scope known gone has nothing to come.
    fn is_covered(&mut self, reader: &mut SliceReader<'_>, order: u64) -> Result<bool, Stopped> {
        let answered = self.outbox.entry(order).filter(|entry| {
            entry.state() == EntryState::Acked && entry.result_epoch() == self.epoch.as_deref()
        });
        let Some(entry) = answered.cloned() else {
            return Ok(false);
        };

        if !entry.is_scoped() {
            let cursor = self.followed.find_cursor(reader, entry.intent().scope())?;
            let clean_seq = cursor.as_ref().and_then(CursorRec::clean_seq);
            return Ok(entry.result_seq().zip(clean_seq).is_some_and(|(seq, clean)| seq <= clean));
        }

        let births = entry.joined_births(self.registry);
        let mut predictions = Vec::new();
        for prediction in entry.predictions() {
            let scope = prediction.scope();
            let gone = self.followed.find_known(reader, scope)? == Some(KnownKind::Gone);
            let cursor = self.followed.find_cursor(reader, scope)?;
            let clean_seq = cursor.as_ref().and_then(CursorRec::clean_seq);
            let answered = prediction.result_seq().zip(clean_seq);
            let received = answered.is_some_and(|(seq, clean)| seq <= clean);
            if !gone && !received {
                predictions.push(prediction.clone());
                continue;
            }

            if !gone && !prediction.covered() {
                for (held_in, name, born) in &births {
                    if let (true, Some(cursor)) = (held_in == scope, &cursor) {
                        self.rebase_joined(reader, &entry, cursor, name, *born)?;
                    }
                }
            }
            predictions.push(prediction.clone().answered(None));
        }

        let covered = predictions.iter().all(ScopedPrediction::covered);
        self.outbox.put(entry.with_predictions(predictions));
        Ok(covered)
    }

    // The next of the acked entries a scope's cursor covers, in the order they were committed and no more of them than one turn takes. What the turn read past the last of them is marked and waits for the next.
    pub(crate) fn settle(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        after: Option<u64>,
        most: usize,
    ) -> Result<SettledThrough, Stopped> {
        let acked = EntryState::Acked.name();
        let standing = match after {
            Some(after) => KeySet::standing_after(&self.handle, acked, after),
            None => KeySet::standing(&self.handle, acked),
        };
        let read = most.saturating_mul(2).max(Self::READ);
        let standing = Selection::first(standing, read, Direction::Ascending);
        let queue = Queue::select(reader, self.registry, &[standing], &Ending::none())?;
        let queue = queue.ok_or(Stopped::Lacking)?;
        self.outbox.join(&queue);

        let mut settled = 0;
        let mut through = after;
        let mut left = false;
        for entry in queue.entries() {
            let order = entry.commit_order();
            let predicted = entry.predictions().iter().any(|held| held.scope() == scope);
            let of_scope = entry.intent().scope() == scope || predicted;
            if !of_scope || !self.is_covered(reader, order)? {
                through = if left { through } else { Some(order) };
                continue;
            }

            if settled == most {
                left = true;
                continue;
            }
            self.outbox.end(order, IntentEvent::Resolve);
            settled += 1;
            through = Some(order);
        }

        let read_all = queue.entries().len() < read;
        match (through, left || !read_all) {
            (Some(through), true) => Ok(SettledThrough::Entry(through)),
            (Some(_) | None, _) => Ok(SettledThrough::All),
        }
    }

    // How many acked entries one turn reads at least, where few of them are covered.
    const READ: usize = 64;

    // Nothing more comes of a scope: what the server answered of it is as covered as it will be, unchanged, and an entry that waited for nothing else ends.
    pub(crate) fn end_scope(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<(), Stopped> {
        for order in self.acked_in(reader, scope)? {
            self.end_scope_of(reader, scope, order)?;
        }
        Ok(())
    }

    // The same of every scope outside a set, whether or not any row of it ever came.
    pub(crate) fn end_outside(
        &mut self,
        reader: &mut SliceReader<'_>,
        set: &[ScopeRef],
    ) -> Result<(), Stopped> {
        let set: BTreeSet<&ScopeRef> = set.iter().collect();
        let written = Queue::read_written(reader, &self.handle)?.ok_or(Stopped::Lacking)?;
        let outside = written.iter().filter(|scope| !set.contains(scope));
        let outside = outside.map(|scope| KeySet::touching_scope(&self.handle, scope));
        let outside: Vec<KeySet> = outside.collect();
        let queue = Queue::read(reader, self.registry, &outside, &Ending::none())?;
        let queue = queue.ok_or(Stopped::Lacking)?;
        self.outbox.join(&queue);

        let acked = queue.entries().iter().filter(|entry| entry.state() == EntryState::Acked);
        for entry in acked {
            let waited: Vec<&ScopeRef> = match entry.is_scoped() {
                true => entry.predictions().iter().map(ScopedPrediction::scope).collect(),
                false => vec![entry.intent().scope()],
            };
            for scope in waited.into_iter().filter(|scope| !set.contains(scope)) {
                self.end_scope_of(reader, scope, entry.commit_order())?;
            }
        }
        Ok(())
    }

    // The same for the commands alone that guessed the births of a scope their answer joined to another's, whose pulls keep failing: what waited for it goes as it stands.
    pub(crate) fn release_joined(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<(), Stopped> {
        for order in self.acked_in(reader, scope)? {
            let births = self.outbox.entry(order).map(|entry| entry.joined_births(self.registry));
            let mut births = births.into_iter().flatten();
            if births.any(|(held_in, _, _)| held_in == *scope) {
                self.end_scope_of(reader, scope, order)?;
            }
        }
        Ok(())
    }

    fn acked_in(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
    ) -> Result<Vec<u64>, Stopped> {
        let touching = KeySet::touching_scope(&self.handle, scope);
        let queue = Queue::read(reader, self.registry, &[touching], &Ending::none())?;
        self.outbox.join(&queue.ok_or(Stopped::Lacking)?);

        let acked = self.outbox.entries().into_iter().filter(|entry| {
            let predicted = entry.predictions().iter().any(|held| held.scope() == scope);
            let of_scope = predicted || !entry.is_scoped() && entry.intent().scope() == scope;
            entry.state() == EntryState::Acked && of_scope
        });
        Ok(acked.map(OutboxEntry::commit_order).collect())
    }

    // An entry without scoped predictions waited for its one scope alone, whatever epoch answered it.
    pub(crate) fn end_scope_of(
        &mut self,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        order: u64,
    ) -> Result<(), Stopped> {
        let Some(entry) = self.outbox.entry(order).cloned() else {
            return Ok(());
        };
        if !entry.is_scoped() {
            self.outbox.end(order, IntentEvent::Resolve);
            return Ok(());
        }

        let predictions = entry.predictions().iter().map(|prediction| {
            let ends = prediction.scope() == scope;
            let prediction = prediction.clone();
            if ends {
                prediction.answered(None)
            } else {
                prediction
            }
        });
        let predictions = predictions.collect();
        self.outbox.put(entry.with_predictions(predictions));
        self.settle_if_covered(reader, order)
    }

    // A command predicted a record in a scope its answer joined to another's, and the scope's rows are in: what later queued entries carry of the birth it guessed takes the record's own, of its row or of its spent id. With neither the first of them makes the record, with what was predicted of it beneath its own values, and the others carry the birth it gives.
    fn rebase_joined(
        &mut self,
        reader: &mut SliceReader<'_>,
        command: &OutboxEntry,
        cursor: &CursorRec,
        name: &RecordName,
        guessed: Stamp,
    ) -> Result<(), Stopped> {
        let scope = cursor.scope();
        let mut born = self.followed.find_birth(reader, cursor, name)?;

        let touching = KeySet::touching_in(&self.handle, name.type_name(), name.id(), scope);
        let queue = Queue::read(reader, self.registry, &[touching], &Ending::none())?;
        self.outbox.join(&queue.ok_or(Stopped::Lacking)?);
        let predicted = command.predicted().into_iter();
        let mut predicted =
            predicted.filter(|(held, delta)| *held == scope && delta.name() == name);
        let registers = predicted.next().into_iter().flat_map(|(_, delta)| delta.registers());
        let registers: Vec<(Box<str>, Register)> =
            registers.map(|(field, register)| (field.into(), register.clone())).collect();

        for queued in self.outbox.places(&[EntryState::Held, EntryState::Ready]) {
            let Some(entry) = self.outbox.entry(queued) else {
                continue;
            };
            if queued < command.commit_order() {
                continue;
            }

            let stamp = entry.stamp();
            let effects = entry.placed_effects().into_iter();
            let carrying = effects.filter(|(_, held, delta)| {
                *held == scope
                    && delta.name() == name
                    && [Slot::Born, Slot::Life]
                        .iter()
                        .any(|slot| delta.stamp(slot) == Some(guessed))
            });
            let carrying: Vec<(DeltaPlace, RecordDelta)> =
                carrying.map(|(place, _, delta)| (place, delta.clone())).collect();

            for (place, delta) in carrying {
                let rebased = match born {
                    Some(born) => {
                        let slots = [Slot::Born, Slot::Life];
                        let slots = slots.iter().filter(|slot| delta.stamp(slot) == Some(guessed));
                        slots.fold(delta.clone(), |delta, slot| delta.restamped(slot, born))
                    }
                    None => {
                        born = Some(stamp);
                        let beneath = registers.iter().map(|(field, register)| {
                            (
                                field.clone(),
                                Register::new(register.value().clone(), stamp),
                            )
                        });
                        let beneath: Vec<(Box<str>, Register)> = beneath.collect();
                        delta.with_registers_beneath(&beneath).born_at(stamp)
                    }
                };
                self.outbox.put_delta(queued, place, rebased);
            }
        }

        Ok(())
    }
}
