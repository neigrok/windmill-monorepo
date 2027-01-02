use std::collections::BTreeSet;

use sync_core::id::{ScopeRef, TreeId};
use sync_core::stamp::Stamp;
use sync_core::versions::Slot;

use crate::errors::Stopped;
use crate::model::outbox_entry::{DeltaPlace, EntryState, IntentEvent, OutboxEntry};
use crate::model::references::{Mapping, RecordMap, RecordName};
use crate::model::write_target::WriteTarget;
use crate::queue::outbox::{Followers, MovedSlot};
use crate::sender::server_answer::{MappedRecord, Refused};
use crate::sender::work::Work;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The records a command's answer resolved, against those its entry was held to by an answer before: what each was called, what it is, and what it was taken for until now.
#[derive(Debug)]
pub struct WriteMap<'w> {
    command: OutboxEntry,
    records: Vec<Resolved<'w>>,
}

#[derive(Debug)]
struct Resolved<'w> {
    mapped: &'w MappedRecord,
    source: RecordName,
    previous: Option<WriteTarget>,
}

impl Resolved<'_> {
    // The record's birth as the answer before said it, where this one says another: a server that made it again.
    fn reborn(&self) -> Option<(Stamp, Stamp)> {
        let born = self.mapped.born()?;
        let previous = self.previous.as_ref().and_then(WriteTarget::born)?;
        (previous != born).then_some((previous, born))
    }
}

impl<'w> WriteMap<'w> {
    pub fn new(command: &OutboxEntry, write: &'w [MappedRecord]) -> Self {
        let records = write.iter().map(|mapped| {
            let source = mapped.source();
            let mut targets = command.write_targets().unwrap_or_default().iter();
            Resolved {
                mapped,
                previous: targets.find(|target| *target.source() == source).cloned(),
                source,
            }
        });

        Self {
            command: command.clone(),
            records: records.collect(),
        }
    }

    // The map reaches what the device holds, in the law's order: a queued delete of a record that another turned out to be is refused, every queued entry is renamed at once, what was predicted of the records takes their births and stamps, the command keeps what it is held to, and a queued write of a slot the server stamped is stamped anew above it.
    pub(crate) fn apply(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
    ) -> Result<(), Stopped> {
        let ranges = self.ranges(work);
        work.join(reader, &ranges)?;

        self.refuse_merged(work, reader)?;
        self.rename(work)?;
        work.rename_rows(reader, self.command.intent().scope(), &self.moved())?;
        self.follow_births(work);
        self.hold_targets(work);
        match self.command.is_scoped() {
            // A scoped command's stamps ride its receipt, which moves them with the rest of what it accepted.
            true => Ok(()),
            false => self.follow_stamps(work),
        }
    }

    // The queued entries the map may reach: those that name one of its records by any name it had, those of a scope one governs, and where the server resolved a record the command never told of, every one that draws a record of its type, since a delete among them may be of that one.
    fn ranges(&self, work: &Work<'_>) -> BTreeSet<KeySet> {
        let handle = work.meta().handle();
        let mut ranges = BTreeSet::new();
        for resolved in &self.records {
            let known = resolved.previous.as_ref().map(WriteTarget::name);
            let names = [resolved.source.clone(), resolved.mapped.name().clone()];
            for name in names.into_iter().chain(known) {
                ranges.extend(KeySet::touching(handle, name.type_name(), name.id()));

                let declared = work.registry().type_decl(name.type_name());
                let tree = name.id().text().and_then(|id| TreeId::new(&id).ok());
                let governs = declared.is_some_and(|declared| declared.governs());
                if let Some(tree) = tree.filter(|_| governs) {
                    let governed = [ScopeRef::Tree(tree.clone()), ScopeRef::Overlay(tree)];
                    ranges.extend(governed.map(|scope| KeySet::touching_scope(handle, &scope)));
                }
            }

            let untold = self.command.write_targets().is_some() && resolved.previous.is_none();
            if untold && resolved.mapped.born().is_some() {
                let type_name = resolved.source.type_name();
                ranges.insert(KeySet::drawing_type(handle, type_name));
            }
        }

        ranges
    }

    // A queued entry that deletes a record under a name the answer shows to be another's would delete what the person never saw: it ends refused, with what hangs on it.
    fn refuse_merged(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
    ) -> Result<(), Stopped> {
        let order = self.command.commit_order();
        let own_scope = self.command.intent().scope();
        let is_scoped = self.command.is_scoped();
        let is_held = self.command.write_targets().is_some();

        let untold = self.records.iter().filter(|resolved| {
            is_held && resolved.previous.is_none() && resolved.mapped.born().is_some()
        });
        let joined = self
            .records
            .iter()
            .filter(|resolved| resolved.previous.is_none() && resolved.mapped.is_joined());

        for (resolved, reads_name) in
            untold.map(|resolved| (resolved, false)).chain(joined.map(|resolved| (resolved, true)))
        {
            let source = &resolved.source;
            let name = resolved.mapped.name();
            let predicted = self.command.predict().iter().map(|delta| delta.name());
            let predicted = predicted.filter(|known| known.type_name() == source.type_name());
            let predicted: Vec<&RecordName> = predicted.collect();

            for queued in work.outbox().places(&[EntryState::Held, EntryState::Ready]) {
                let Some(entry) = work.outbox().entry(queued) else {
                    continue;
                };
                let later = queued > order;
                let reachable = match (is_scoped, reads_name) {
                    (true, _) => later && entry.intent().scope() == own_scope,
                    (false, false) => later,
                    (false, true) => true,
                };

                let deletes = entry.intent().written().iter().any(|delta| {
                    let deleted = delta.name();
                    let is_death = delta.life().is_some_and(|life| !life.is_alive());
                    let is_other = deleted.type_name() == source.type_name()
                        && deleted != source
                        && deleted != name
                        && (predicted.is_empty() || predicted.contains(&deleted));
                    is_death
                        && match reads_name {
                            true => deleted == source,
                            false => is_other,
                        }
                });
                if reachable && deletes {
                    let refused = Refused::new("target-merged");
                    work.end_refused(reader, queued, IntentEvent::TargetMerged, &refused)?;
                }
            }
        }

        Ok(())
    }

    // Every queued entry renamed at once: by the records the answer joined, and in the entries after the command by those it resolves otherwise than before.
    fn rename(&self, work: &mut Work<'_>) -> Result<(), Stopped> {
        let order = self.command.commit_order();
        let scope = self.command.intent().scope();
        let mapping = |from: &RecordName, resolved: &Resolved<'_>| {
            Mapping::new(from.clone(), resolved.mapped.id().clone(), scope.clone())
        };

        let mut joins = Vec::new();
        let mut replayed = Vec::new();
        for resolved in &self.records {
            match &resolved.previous {
                Some(previous) => replayed.push(mapping(&previous.name(), resolved)),
                None if resolved.mapped.is_joined() => {
                    joins.push(mapping(&resolved.source, resolved));
                }
                None => {}
            }
        }
        // An opted command's map says only what moved, and reaches nothing committed before it.
        if self.command.is_scoped() {
            joins.retain(|mapping| *mapping.from() != mapping.name());
            replayed.retain(|mapping| *mapping.from() != mapping.name());
        }
        let both = [joins.as_slice(), replayed.as_slice()].concat();
        if both.is_empty() {
            return Ok(());
        }

        let registry = work.registry();
        let earlier_map = RecordMap::new(registry, &joins);
        let later_map = RecordMap::new(registry, &both);
        for queued in work.outbox().places(&[EntryState::Held, EntryState::Ready]) {
            let Some(entry) = work.outbox().entry(queued).cloned() else {
                continue;
            };

            let renamed = match queued > order {
                true => entry.renamed(registry, &later_map, &replayed)?,
                false if self.command.is_scoped() || joins.is_empty() => continue,
                false => entry.renamed(registry, &earlier_map, &[])?,
            };
            work.outbox_mut().put(renamed);
        }

        // The command's own predictions follow, and never what it sent.
        let moved = both.into_iter().filter(|mapping| *mapping.from() != mapping.name());
        let own_map = RecordMap::new(registry, &moved.collect::<Vec<Mapping>>());
        if let Some(command) = work.outbox().entry(order).cloned() {
            let renamed = command.predictions_renamed(registry, &own_map)?;
            let renamed = match own_map.moves_scopes() {
                true => renamed.with_predictions_merged(),
                false => renamed,
            };
            work.outbox_mut().put(renamed);
        }

        Ok(())
    }

    // The ids the answer moved, the joins first, which a product's rows follow as the queue does.
    fn moved(&self) -> Vec<Mapping> {
        let scope = self.command.intent().scope();
        let moved = |is_replayed: bool| {
            let records =
                self.records.iter().filter(move |it| it.previous.is_some() == is_replayed);
            records.filter_map(move |resolved| {
                let known = resolved.previous.as_ref().map(WriteTarget::name);
                let from = known.unwrap_or_else(|| resolved.source.clone());
                let id = resolved.mapped.id().clone();
                (from.id() != &id).then(|| Mapping::new(from, id, scope.clone()))
            })
        };
        moved(false).chain(moved(true)).collect()
    }

    // A record the server made again has another birth: what later entries carry of the one before takes it.
    fn follow_births(&self, work: &mut Work<'_>) {
        let followed: &[EntryState] = match self.command.is_scoped() {
            true => &[EntryState::Held, EntryState::Ready],
            false => &[EntryState::Held, EntryState::Ready, EntryState::Sent],
        };
        let followers = Followers::new(work.outbox(), followed);

        for resolved in &self.records {
            let Some((from, to)) = resolved.reborn() else {
                continue;
            };
            let moved = MovedSlot {
                scope: self.command.intent().scope().clone(),
                name: resolved.mapped.name().clone(),
                slot: Slot::Life,
                births: true,
                queued_only: false,
                from,
                to,
            };
            work.outbox_mut().follow(self.command.commit_order(), &moved, &followers);
        }
    }

    // The command keeps each record it is held to, by the name it was called with.
    fn hold_targets(&self, work: &mut Work<'_>) {
        let order = self.command.commit_order();
        let Some(command) = work.outbox().entry(order).cloned() else {
            return;
        };

        let mut targets = command.write_targets().unwrap_or_default().to_vec();
        for resolved in &self.records {
            let id = resolved.mapped.id().clone();
            let held = targets.iter().position(|target| *target.source() == resolved.source);
            let known = held.and_then(|place| targets[place].born());
            let born = resolved.mapped.born().or(known);
            let target = WriteTarget::new(resolved.source.clone(), id, born);
            match held {
                Some(place) => targets[place] = target,
                None => targets.push(target),
            }
        }
        work.outbox_mut().put(command.with_write_targets(targets));
    }

    // The births and stamps the server gave: what the command predicted takes them, and what later entries carry of that, and each queued entry that writes such a slot itself goes over the server's stamp with one of its own.
    fn follow_stamps(&self, work: &mut Work<'_>) -> Result<(), Stopped> {
        let order = self.command.commit_order();
        let scope = self.command.intent().scope();
        let unsettled = [EntryState::Held, EntryState::Ready, EntryState::Sent];
        let followers = Followers::new(work.outbox(), &unsettled);

        for resolved in &self.records {
            let mapped = resolved.mapped;
            let Some(command) = work.outbox().entry(order).cloned() else {
                return Ok(());
            };
            for (place, delta) in command.predict().iter().enumerate() {
                if delta.name() != mapped.name() {
                    continue;
                }

                let place = DeltaPlace::Predicted(place);
                let outbox = work.outbox_mut();
                for (field, stamp) in mapped.fields() {
                    let slot = Slot::Field(field.clone());
                    outbox.restamp(order, place, &slot, *stamp, &followers);
                }
                if let Some(born) = mapped.born() {
                    outbox.restamp(order, place, &Slot::Life, born, &followers);
                }
            }
        }

        let stamps = self.records.iter().flat_map(|resolved| {
            let born = resolved.mapped.born();
            born.into_iter().chain(resolved.mapped.fields().values().copied())
        });
        let stamps: Vec<Stamp> = stamps.collect();
        work.observe(&stamps);

        let mut rewritten = Vec::new();
        for queued in work.outbox().places(&[EntryState::Held, EntryState::Ready]) {
            let Some(entry) = work.outbox().entry(queued) else {
                continue;
            };

            let effects = entry.placed_effects().into_iter();
            let mut named = Vec::new();
            for (place, _, delta) in effects.filter(|(_, held, _)| *held == scope) {
                let mapped = self.records.iter().map(|resolved| resolved.mapped);
                for mapped in mapped.filter(|mapped| mapped.name() == delta.name()) {
                    let fields = mapped.fields().keys().map(|field| Slot::Field(field.clone()));
                    let life = mapped.born().map(|_| Slot::Life);
                    let written = fields.chain(life).filter(|slot| delta.stamp(slot).is_some());
                    named.extend(written.map(|slot| (place, slot)));
                }
            }
            if !named.is_empty() {
                rewritten.push((queued, named));
            }
        }

        work.stamp_anew(&rewritten, &followers)
    }
}
