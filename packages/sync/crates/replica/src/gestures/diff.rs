use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::fields::{FieldKind, Writer};
use sync_core::declarations::registry::Registry;
use sync_core::id::GestureId;
use sync_core::json::Json;
use sync_core::limits::STORED_MAX_DEPTH;
use sync_core::number::Number;
use sync_core::record::{Born, Life, LifeState, Record, Register};
use sync_core::stamp::Stamp;

use crate::errors::{Malformed, MalformedReason};
use crate::gestures::gesture::{ChangeKind, Gesture};
use crate::model::intent::{Guard, Intent, RecordDelta};
use crate::model::notice::NoticeContent;
use crate::model::references::RecordName;
use crate::model::scope_records::SpentId;
use crate::views::view::View;

// What a gesture writes at its stamp: one delta for each record it changes, in the order of its changes and each beside the place of its change, and the guards it is held to.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    deltas: Vec<(usize, RecordDelta)>,
    guards: Vec<Guard>,
}

impl Diff {
    // The law's diff of a gesture against what is drawn, with each register it lists guarded at the stamp it bears in what is stored. A change that would write nothing gives no delta. What only the store can refuse is refused here: a change of a record that is not drawn, a revive of an id whose birth nothing remembers, and two changes that write one record.
    pub fn new(
        registry: &Registry,
        gesture: &Gesture,
        drawn: &View,
        stored: &View,
        spent: &[SpentId],
        stamp: Stamp,
        now: u64,
    ) -> Result<Self, Malformed> {
        let scope = gesture.scope();
        let alive = Life::new(LifeState::Alive, stamp);
        let dead = Life::new(LifeState::Dead, stamp);

        // The births the spent ids remember, by the name of the record each was: a revive finds its own without reading the others.
        let remembered = spent.iter().map(|spent| {
            let name = RecordName::new(spent.type_name(), spent.id().clone());
            (name, Born::new(spent.born()))
        });
        let remembered: BTreeMap<RecordName, Born> = remembered.collect();

        let mut deltas = Vec::new();
        let mut written = BTreeSet::new();
        for (place, change) in gesture.changes().iter().enumerate() {
            let name = change.name();
            let type_decl = change.type_decl();
            let current = drawn.record(name);
            let born = current.and_then(|current| current.lattices().born().copied());
            let absent = Malformed::at(MalformedReason::Absent, place);

            // The registers the change writes over a record: each value it names that the record does not hold already, and over no record each value it names.
            let written_over = |over: Option<&Record>| -> Vec<(&str, Register)> {
                let named = change.fields().iter().filter_map(|(field, value)| {
                    let Some(declared) = type_decl.field(field) else {
                        unreachable!("a change names fields of its own type")
                    };
                    let held = over.and_then(|record| record.lattices().register(declared));
                    let differs = held.is_none_or(|held| held.value() != value);
                    differs.then(|| (&**field, Register::new(value.clone(), stamp)))
                });
                named.collect()
            };

            let delta = match change.kind() {
                // A create of a record that is drawn, alive or dead, is dropped. A client's time field it leaves out is the commit's one moment.
                ChangeKind::Create => {
                    if current.is_some() {
                        continue;
                    }

                    let mut registers = written_over(None);
                    let timed = type_decl.fields().iter().filter(|field| {
                        matches!(field.kind(), FieldKind::Time) && field.writer() == Writer::Client
                    });
                    for field in timed {
                        if !registers.iter().any(|(named, _)| *named == field.name()) {
                            let moment = Json::Number(Number::count(now));
                            registers.push((field.name(), Register::new(moment, stamp)));
                        }
                    }

                    let born = Some(Born::new(stamp));
                    RecordDelta::new(registry, scope, name.clone(), born, Some(alive), &registers)
                }
                ChangeKind::Update => {
                    let registers = written_over(Some(current.ok_or(absent)?));
                    if registers.is_empty() {
                        continue;
                    }

                    RecordDelta::new(registry, scope, name.clone(), born, None, &registers)
                }
                ChangeKind::Remove => {
                    current.ok_or(absent)?;
                    RecordDelta::new(registry, scope, name.clone(), born, Some(dead), &[])
                }
                // A revive is born as the record it finds drawn, or as the spent id of a record that is gone.
                ChangeKind::Revive => {
                    let born = born.or(remembered.get(name).copied());
                    let born = born.ok_or(Malformed::at(MalformedReason::NoBorn, place))?;

                    let registers = written_over(current);
                    RecordDelta::new(
                        registry,
                        scope,
                        name.clone(),
                        Some(born),
                        Some(alive),
                        &registers,
                    )
                }
                // A put that leaves a record of a whole-put type present writes every field it names, changed or not, under a fresh life.
                ChangeKind::Put { present: true } if type_decl.whole_put() => {
                    let registers = written_over(None);
                    RecordDelta::new(registry, scope, name.clone(), None, Some(alive), &registers)
                }
                // A put that makes the record present diffs against no record: the server keeps no field of a dead keyed record.
                ChangeKind::Put { present } => {
                    let life_before =
                        current.and_then(|current| current.lattices().life().copied());
                    let present_before = life_before.is_some_and(|life| life.is_alive());
                    let life = match (present, present_before) {
                        (true, false) => Some(alive),
                        (false, true) => Some(dead),
                        (true, true) | (false, false) => life_before,
                    };
                    // A record that was never drawn has no life to remove.
                    let Some(life) = life else {
                        continue;
                    };

                    let makes_present = present && !present_before;
                    let registers = written_over(current.filter(|_| !makes_present));
                    if registers.is_empty() && Some(life) == life_before {
                        continue;
                    }

                    RecordDelta::new(registry, scope, name.clone(), None, Some(life), &registers)
                }
                ChangeKind::Write => {
                    let registers = written_over(current);
                    if registers.is_empty() {
                        continue;
                    }

                    RecordDelta::new(registry, scope, name.clone(), None, None, &registers)
                }
            };

            // An intent changes a record once: a second change of it that writes too is refused, and one that writes nothing is no change. The names written are a set, so a gesture of thousands is not read once for each of its changes.
            if !written.insert(name) {
                return Err(Malformed::at(MalformedReason::Twice, place));
            }
            deltas.push((place, delta));
        }

        let guards = gesture.guarded().iter().map(|(name, field)| {
            let stands = stored.record(name).and_then(|record| {
                let declared = record.type_decl().field(field)?;
                record.lattices().register(declared)
            });
            Guard::new(
                registry,
                scope,
                name.clone(),
                field,
                stands.map(Register::stamp),
            )
        });

        Ok(Self {
            deltas,
            guards: guards.collect(),
        })
    }

    // Why no string of it may be stored: a delta or a guard that holds U+0000, the delta's by the place of its change.
    pub fn nul(&self) -> Option<Malformed> {
        let mut deltas = self.deltas.iter();
        if let Some((place, _)) = deltas.find(|(_, delta)| delta.holds_nul()) {
            return Some(Malformed::at(MalformedReason::Nul, *place));
        }

        let guarded = self.guards.iter().any(|guard| guard.to_json().holds_nul());
        guarded.then(|| Malformed::new(MalformedReason::Nul))
    }

    // Why its deltas cannot all be stored: one nests past what the deepest form that can come to hold a written delta leaves it, by the place of its change. That form is a notice's, where the delta is a dependent's, so the bound holds a written delta wherever a refusal later folds it.
    pub fn too_deep(&self) -> Option<Malformed> {
        let bound = STORED_MAX_DEPTH - NoticeContent::CONTAINERS_OVER_A_DELTA;
        let mut deltas = self.deltas.iter();
        let (place, _) = deltas.find(|(_, delta)| delta.to_json().depth() > bound)?;

        Some(Malformed::at(MalformedReason::TooDeep, *place))
    }

    // The law's grouping under a gesture id: one intent of every delta, or one for each record with that record's guards, a guard on a record no delta writes going with the first. A gesture that writes nothing has no intent, and its guards go with none.
    pub fn intents(self, gesture: &Gesture, gesture_id: &GestureId) -> Vec<Intent> {
        let scope = gesture.scope();
        let deltas: Vec<RecordDelta> = self.deltas.into_iter().map(|(_, delta)| delta).collect();
        if deltas.is_empty() {
            return Vec::new();
        }
        if gesture.is_one_intent() {
            return vec![Intent::new(
                scope.clone(),
                gesture_id.clone(),
                deltas,
                self.guards,
            )];
        }

        // The guards by the record each is on, in the gesture's order, so that no delta reads them all.
        let written: BTreeSet<&RecordName> = deltas.iter().map(RecordDelta::name).collect();
        let mut placed: BTreeMap<RecordName, Vec<Guard>> = BTreeMap::new();
        let mut unplaced = Vec::new();
        for guard in self.guards {
            if written.contains(guard.name()) {
                placed.entry(guard.name().clone()).or_default().push(guard);
            } else {
                unplaced.push(guard);
            }
        }

        let mut intents = Vec::new();
        for delta in deltas {
            let own = placed.remove(delta.name()).unwrap_or_default();
            let guards: Vec<Guard> = own.into_iter().chain(unplaced.drain(..)).collect();
            intents.push(Intent::new(
                scope.clone(),
                gesture_id.clone(),
                vec![delta],
                guards,
            ));
        }
        intents
    }
}
