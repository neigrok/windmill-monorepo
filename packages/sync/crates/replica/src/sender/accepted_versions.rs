use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::ScopeRef;
use sync_core::receipt::EffectReceipt;
use sync_core::stamp::Stamp;
use sync_core::versions::{Slot, SlotVersion};

use crate::errors::Stopped;
use crate::model::outbox_entry::{DeltaPlace, EntryState};
use crate::model::references::RecordName;
use crate::queue::outbox::{Followers, MovedSlot};
use crate::sender::server_answer::MappedRecord;
use crate::sender::work::Work;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The stamps a server accepted a command's writes at, by record in its scope and each slot once: those its receipt says, and for its own scope those its write map says besides.
#[derive(Debug)]
pub struct AcceptedVersions(BTreeMap<(ScopeRef, RecordName), Vec<(Slot, Stamp)>>);

impl AcceptedVersions {
    pub fn new(own_scope: &ScopeRef, effects: &[EffectReceipt], write: &[MappedRecord]) -> Self {
        let mut accepted: BTreeMap<(ScopeRef, RecordName), Vec<(Slot, Stamp)>> = BTreeMap::new();
        for effect in effects {
            for row in effect.rows() {
                let name = RecordName::new(row.type_name(), row.id().clone());
                let slots = accepted.entry((effect.scope().clone(), name)).or_default();
                let stamped = row.slots().iter().filter_map(|version| match version {
                    SlotVersion::Born(stamp)
                    | SlotVersion::Life(stamp)
                    | SlotVersion::Field(_, stamp) => Some((version.slot(), *stamp)),
                    SlotVersion::Text(..) => None,
                });
                slots.extend(stamped);
            }
        }

        for mapped in write {
            let slots = accepted.entry((own_scope.clone(), mapped.name().clone())).or_default();
            let born = mapped.born().into_iter();
            let born = born.flat_map(|born| [(Slot::Born, born), (Slot::Life, born)]);
            let fields = mapped.fields().iter();
            let fields = fields.map(|(field, stamp)| (Slot::Field(field.clone()), *stamp));
            for (slot, stamp) in born.chain(fields) {
                if slots.iter().all(|(held, _)| *held != slot) {
                    slots.push((slot, stamp));
                }
            }
        }

        Self(accepted)
    }

    fn stamp(&self, scope: &ScopeRef, name: &RecordName, slot: &Slot) -> Option<Stamp> {
        let slots = self.0.get(&(scope.clone(), name.clone()))?;
        slots.iter().find(|(held, _)| held == slot).map(|(_, stamp)| *stamp)
    }

    // The versions reach what the device holds of the command: its predictions stand at them, and what later queued entries carry of its writes, of its predictions and of its last receipt follows. The deltas it sent never change. A later queued write of a slot that took a version is stamped anew above it.
    pub(crate) fn apply(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        order: u64,
        previous: &Self,
    ) -> Result<(), Stopped> {
        let stamps = self.0.values().flatten().map(|(_, stamp)| *stamp);
        let stamps: Vec<Stamp> = stamps.collect();
        work.observe(&stamps);

        // A guard on a slot follows it as a delta does, so the entries that only guard a record are among them.
        let handle = work.meta().handle();
        let names = self.0.keys().map(|(_, name)| name);
        let touching: BTreeSet<KeySet> =
            names.flat_map(|name| KeySet::touching(handle, name.type_name(), name.id())).collect();
        work.join(reader, &touching)?;
        let queued = [EntryState::Held, EntryState::Ready];
        let followers = Followers::new(work.outbox(), &queued);

        let mut rewritten = Vec::new();
        for later in work.outbox().places(&queued) {
            let Some(entry) = work.outbox().entry(later).filter(|_| later > order) else {
                continue;
            };

            let mut named: Vec<(DeltaPlace, Slot)> = Vec::new();
            for (place, scope, delta) in entry.placed_effects() {
                let own = delta.slots_since(&entry.stamp()).into_iter();
                let versioned = own.filter(|slot| self.stamp(scope, delta.name(), slot).is_some());
                named.extend(versioned.map(|slot| (place, slot)));
            }
            if !named.is_empty() {
                rewritten.push((later, named));
            }
        }

        for ((scope, name), slots) in &self.0 {
            for (slot, to) in slots {
                let follow = |work: &mut Work<'_>, from: Option<Stamp>| {
                    let Some(from) = from.filter(|from| from != to) else {
                        return;
                    };
                    let moved = MovedSlot {
                        scope: scope.clone(),
                        name: name.clone(),
                        slot: match slot {
                            Slot::Born => Slot::Life,
                            Slot::Life | Slot::Field(_) | Slot::Text(_) => slot.clone(),
                        },
                        births: *slot == Slot::Born,
                        queued_only: true,
                        from,
                        to: *to,
                    };
                    work.outbox_mut().follow(order, &moved, &followers);
                };
                follow(work, previous.stamp(scope, name, slot));

                let Some(command) = work.outbox().entry(order).cloned() else {
                    return Ok(());
                };
                let own = command.placed_effects().into_iter();
                let own = own.filter(|(_, held, delta)| *held == scope && delta.name() == name);
                let (written, predicted): (Vec<_>, Vec<_>) =
                    own.partition(|(place, ..)| match place {
                        DeltaPlace::Written(_) => true,
                        DeltaPlace::Predicted(_) | DeltaPlace::Scoped { .. } => false,
                    });
                for (_, _, delta) in written {
                    follow(work, delta.stamp(slot));
                }

                for (place, _, delta) in predicted {
                    match slot {
                        Slot::Life | Slot::Field(_) | Slot::Text(_) => {
                            work.outbox_mut().restamp(order, place, slot, *to, &followers);
                        }
                        Slot::Born => {
                            let Some(from) = delta.stamp(&Slot::Born) else {
                                continue;
                            };
                            let born = delta.clone().restamped(&Slot::Born, *to);
                            let born = match delta.creates() {
                                true => born.restamped(&Slot::Life, *to),
                                false => born,
                            };
                            work.outbox_mut().put_delta(order, place, born);
                            follow(work, Some(from));
                        }
                    }
                }
            }
        }

        work.stamp_anew(&rewritten, &followers)
    }
}
