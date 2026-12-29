use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::declarations::fields::{FieldKind, Writer};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{TextBase, TextWrite};
use sync_core::id::{GestureId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::limits::{ByteCount, STORED_MAX_DEPTH};
use sync_core::number::Number;
use sync_core::record::{Born, Life, LifeState, Record, Register, Text};
use sync_core::stamp::Stamp;

use crate::errors::{Malformed, MalformedReason};
use crate::gestures::command::Command;
use crate::gestures::gesture::{Change, ChangeKind, Gesture};
use crate::model::intent::{Cmd, Guard, Intent, RecordDelta, ScopedPrediction};
use crate::model::notice::NoticeContent;
use crate::model::references::RecordName;
use crate::model::scope_records::SpentId;
use crate::views::view::Records;

// What the changes of one record write, before they are a delta: a move and an update of one record meet here and leave as one.
struct Written<'g> {
    place: usize,
    name: &'g RecordName,
    kind: ChangeKind,
    folded: bool,
    born: Option<Born>,
    life: Option<Life>,
    registers: Vec<(&'g str, Register)>,
    texts: Vec<(&'g str, TextWrite)>,
}

// What a gesture writes at its stamp: one delta for each record it changes, in the order of its changes and each beside the place of its change, the command it calls with a delta for each record that predicts, in the gesture's scope or scope by scope, the guards it is held to, and the text each text it edits was edited from, by its record and then by its field, so that an intent finds its own without reading the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    deltas: Vec<(usize, RecordDelta)>,
    cmd: Option<Cmd>,
    predicted: Vec<RecordDelta>,
    projected: Option<Vec<ScopedPrediction>>,
    guards: Vec<Guard>,
    edited_from: BTreeMap<RecordName, BTreeMap<Box<str>, Box<str>>>,
}

impl Diff {
    // The law's diff of a gesture against the records it names, as they are drawn, in its own scope and in each other its command predicts in. Each register it lists is guarded at the stamp it bears in what is stored, and each text it edits is based on what is confirmed. A change that would write nothing gives no delta. What only the store can refuse is refused here: a change of a record that is not drawn, a revive of an id whose birth nothing remembers, and two changes that write one record.
    pub fn new(
        registry: &Registry,
        gesture: &Gesture<Change>,
        records: &Records,
        elsewhere: &BTreeMap<ScopeRef, Records>,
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

        let mut written: Vec<Written<'_>> = Vec::new();
        let mut written_at: BTreeMap<&RecordName, usize> = BTreeMap::new();
        let mut edited_from = BTreeMap::new();
        for (place, change) in gesture.changes().iter().enumerate() {
            let name = change.name();
            let type_decl = change.type_decl();
            let current = records.drawn(name);
            let confirmed = records.confirmed(name);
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
            // The texts the change edits over a record: each it names that is not the text drawn there.
            let edited_over = |over: Option<&Record>| -> Vec<(&str, TextWrite)> {
                let named = change.texts().iter().filter_map(|(field, edit)| {
                    let Some(declared) = type_decl.field(field) else {
                        unreachable!("a change names fields of its own type")
                    };
                    let shown =
                        over.and_then(|record| record.text(declared)).map_or("", Text::text);
                    let head = confirmed.and_then(|record| record.text(declared));
                    Some((&**field, edit.write(shown, head)?))
                });
                named.collect()
            };

            let (born, life, registers, texts) = match change.kind() {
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
                    let texts = edited_over(None);
                    (born, Some(alive), registers, texts)
                }
                // A move is an update of the one field its anchor placed: dropped at the key it holds, it writes nothing.
                ChangeKind::Update | ChangeKind::Move => {
                    let current = current.ok_or(absent)?;
                    let registers = written_over(Some(current));
                    let texts = edited_over(Some(current));
                    if registers.is_empty() && texts.is_empty() {
                        continue;
                    }

                    (born, None, registers, texts)
                }
                ChangeKind::Remove => {
                    current.ok_or(absent)?;
                    (born, Some(dead), Vec::new(), Vec::new())
                }
                // A revive is born as the record it finds drawn, or as the spent id of a record that is gone.
                ChangeKind::Revive => {
                    let born = born.or(remembered.get(name).copied());
                    let born = born.ok_or(Malformed::at(MalformedReason::NoBorn, place))?;

                    let registers = written_over(current);
                    (Some(born), Some(alive), registers, Vec::new())
                }
                // A put that leaves a record of a whole-put type present writes every field it names, changed or not, under a fresh life. Such a type declares no text.
                ChangeKind::Put { present: true } if type_decl.whole_put() => {
                    let registers = written_over(None);
                    (None, Some(alive), registers, Vec::new())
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
                    let over = current.filter(|_| !makes_present);
                    let registers = written_over(over);
                    let texts = edited_over(over);
                    if registers.is_empty() && texts.is_empty() && Some(life) == life_before {
                        continue;
                    }

                    (None, Some(life), registers, texts)
                }
                ChangeKind::Write => {
                    let registers = written_over(current);
                    let texts = edited_over(current);
                    if registers.is_empty() && texts.is_empty() {
                        continue;
                    }

                    (None, None, registers, texts)
                }
            };

            // What a text was edited from is the text its write is based on, and the confirmed head's where it is based on that head's rev.
            let mut bases = BTreeMap::new();
            for (field, write) in &texts {
                let from = match write.base() {
                    TextBase::Text(from) => from.clone(),
                    TextBase::Rev(_) => {
                        let declared = type_decl.field(field);
                        let head = declared.and_then(|declared| confirmed?.text(declared));
                        let Some(head) = head else {
                            unreachable!("a text is based on a rev of the head it was edited from")
                        };
                        head.text().into()
                    }
                };
                bases.insert(Box::from(*field), from);
            }
            if !bases.is_empty() {
                edited_from.insert(name.clone(), bases);
            }

            // An intent changes a record once, and a change that writes nothing is none. A move and an update of one record are one change: what the second writes joins the first, where the first stands. Any other second change that writes is refused, and so is a third. The records written are found by name, so a gesture of thousands is not read once for each of its changes.
            let Some(at) = written_at.get(name).copied() else {
                written_at.insert(name, written.len());
                written.push(Written {
                    place,
                    name,
                    kind: change.kind(),
                    folded: false,
                    born,
                    life,
                    registers,
                    texts,
                });
                continue;
            };
            let earlier = &mut written[at];
            let one_change = matches!(
                (earlier.kind, change.kind()),
                (ChangeKind::Move, ChangeKind::Update) | (ChangeKind::Update, ChangeKind::Move)
            );
            if !one_change || earlier.folded {
                return Err(Malformed::at(MalformedReason::Twice, place));
            }
            earlier.registers.extend(registers);
            earlier.texts.extend(texts);
            earlier.folded = true;
        }

        let deltas = written.iter().map(|written| {
            let delta = RecordDelta::new(
                registry,
                scope,
                written.name.clone(),
                written.born,
                written.life,
                &written.registers,
                &written.texts,
            );
            (written.place, delta)
        });
        let deltas: Vec<(usize, RecordDelta)> = deltas.collect();

        let predictions = gesture.command().into_iter().flat_map(Command::predictions);
        let predicted =
            predictions.map(|predicted| predicted.delta(registry, scope, records, stamp));
        let predicted = predicted.collect::<Result<Vec<RecordDelta>, Malformed>>()?;

        let projections = gesture.command().and_then(Command::projections);
        let projected = projections.map(|projections| {
            let drawn = projections.iter().map(|projection| {
                let records = elsewhere.get(projection.scope()).unwrap_or(records);
                projection.drawn(registry, records, stamp)
            });
            drawn.collect::<Result<Vec<ScopedPrediction>, Malformed>>()
        });
        let projected = projected.transpose()?;

        let guards = gesture.guarded().iter().map(|(name, field)| {
            let stands = records.stored(name).and_then(|record| {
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
            cmd: gesture.command().map(Command::cmd).cloned(),
            predicted,
            projected,
            guards: guards.collect(),
            edited_from,
        })
    }

    // Every delta of the gesture, in the order of its changes and each text with the one it was edited from: what a notice of a gesture refused whole holds.
    pub fn refused_deltas(&self) -> Vec<RecordDelta> {
        let deltas = self.deltas.iter().map(|(_, delta)| {
            let edited_from = self.edited_from.get(delta.name()).into_iter().flatten();
            let edited_from =
                edited_from.map(|(field, from)| (field.clone(), Json::String(from.clone())));
            delta.clone().with_text_bases(&Object::by_name(edited_from.collect()))
        });
        deltas.collect()
    }

    // The command it calls, as the server hears it.
    pub fn cmd(&self) -> Option<&Cmd> {
        self.cmd.as_ref()
    }

    // What its command predicts, one delta for each prediction in their order. They are drawn on the device and leave it with no intent.
    pub fn predicted(&self) -> &[RecordDelta] {
        &self.predicted
    }

    // What its command predicts scope by scope, where it writes in several.
    pub fn projected(&self) -> Option<&[ScopedPrediction]> {
        self.projected.as_deref()
    }

    // The bytes of what its command predicts scope by scope, as the law measures them.
    pub fn projected_bytes(&self) -> ByteCount {
        let projected = self.projected.iter().flatten();
        let written = projected.map(|prediction| prediction.written().object()).collect();
        ByteCount::new(Canonical::new(&Json::Array(written)).as_str().len())
    }

    // Why no string of it may be stored: a delta, a command, what that predicts or a guard that holds U+0000, the delta's by the place of its change.
    pub fn nul(&self) -> Option<Malformed> {
        let mut deltas = self.deltas.iter();
        if let Some((place, _)) = deltas.find(|(_, delta)| delta.holds_nul()) {
            return Some(Malformed::at(MalformedReason::Nul, *place));
        }

        let called = self.cmd.iter().any(|cmd| cmd.to_json().holds_nul());
        let mut projected = self.projected.iter().flatten().flat_map(ScopedPrediction::deltas);
        let predicted = self.predicted.iter().any(RecordDelta::holds_nul)
            || projected.any(RecordDelta::holds_nul);
        let guarded = self.guards.iter().any(|guard| guard.to_json().holds_nul());
        (called || predicted || guarded).then(|| Malformed::new(MalformedReason::Nul))
    }

    // Why its deltas cannot all be stored: one nests past what the deepest form that can come to hold a written delta leaves it, by the place of its change. That form is a notice's, where the delta is a dependent's, so the bound holds a written delta wherever a refusal later folds it, and a command and what it predicts, which a notice holds no deeper. What a command predicts in a scope of its own lies there whole where a delta would.
    pub fn too_deep(&self) -> Option<Malformed> {
        let bound = STORED_MAX_DEPTH - NoticeContent::CONTAINERS_OVER_A_DELTA;
        let mut deltas = self.deltas.iter();
        if let Some((place, _)) = deltas.find(|(_, delta)| delta.to_json().depth() > bound) {
            return Some(Malformed::at(MalformedReason::TooDeep, *place));
        }

        let called = self.cmd.iter().any(|cmd| cmd.to_json().depth() > bound);
        let predicted = self.predicted.iter().any(|delta| delta.to_json().depth() > bound);
        let mut projected = self.projected.iter().flatten();
        let predicted =
            predicted || projected.any(|prediction| prediction.written().object().depth() > bound);
        (called || predicted).then(|| Malformed::new(MalformedReason::TooDeep))
    }

    // Each capped type of which what is stored would show more records once the deltas are stored too, with how many more, in the order the gesture first writes one of the type: what a cap is held against. A held delete is no part of what is stored, so its record still shows and still counts.
    pub fn growth(&self, registry: &Registry, records: &Records) -> Vec<(Arc<TypeDecl>, u64)> {
        let mut shown_and_hidden: Vec<(&Arc<TypeDecl>, u64, u64)> = Vec::new();
        for (_, delta) in &self.deltas {
            let name = delta.name();
            let declared = registry.type_decl(name.type_name());
            let Some(type_decl) = declared.filter(|declared| declared.cap().is_some()) else {
                continue;
            };

            let shows = records.stored(name).is_some_and(Record::is_visible);
            let would_show = records.stored_would_show(type_decl, delta);

            let mut counted = shown_and_hidden.iter();
            let at = match counted.position(|(counted, _, _)| counted.name() == type_decl.name()) {
                Some(at) => at,
                None => {
                    shown_and_hidden.push((type_decl, 0, 0));
                    shown_and_hidden.len() - 1
                }
            };
            let (_, shown, hidden) = &mut shown_and_hidden[at];
            *shown += u64::from(!shows && would_show);
            *hidden += u64::from(shows && !would_show);
        }

        let grown = shown_and_hidden.into_iter().filter(|(_, shown, hidden)| shown > hidden);
        grown.map(|(type_decl, shown, hidden)| (Arc::clone(type_decl), shown - hidden)).collect()
    }

    // The law's grouping under a gesture id: one intent of every delta, or one for each record with that record's guards, a guard on a record no delta writes going with the first. A gesture that writes nothing and calls nothing has no intent, and its guards go with none.
    pub fn intents(&self, gesture: &Gesture<Change>, gesture_id: &GestureId) -> Vec<Intent> {
        let scope = gesture.scope();
        let deltas: Vec<RecordDelta> = self.deltas.iter().map(|(_, delta)| delta.clone()).collect();
        if deltas.is_empty() && self.cmd.is_none() {
            return Vec::new();
        }
        if gesture.is_one_intent() {
            return vec![Intent::new(
                scope.clone(),
                gesture_id.clone(),
                deltas,
                self.guards.clone(),
                self.cmd.clone(),
            )];
        }

        // The guards by the record each is on, in the gesture's order, so that no delta reads them all.
        let written: BTreeSet<&RecordName> = deltas.iter().map(RecordDelta::name).collect();
        let mut placed: BTreeMap<RecordName, Vec<Guard>> = BTreeMap::new();
        let mut unplaced = Vec::new();
        for guard in &self.guards {
            if written.contains(guard.name()) {
                placed.entry(guard.name().clone()).or_default().push(guard.clone());
            } else {
                unplaced.push(guard.clone());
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
                None,
            ));
        }
        intents
    }

    // The texts an intent's deltas were edited from, as its entry keeps them: each under the name of its record and its field, `jcs([type, id, field])`. None of an intent that edits no text.
    pub fn base_texts(&self, intent: &Intent) -> Option<Object> {
        let written = intent.written().iter().map(RecordDelta::name);
        let kept = written.filter_map(|name| Some((name, self.edited_from.get(name)?)));
        let kept = kept.flat_map(|(name, bases)| bases.iter().map(move |base| (name, base)));

        let texts = kept.map(|(name, (field, from))| {
            let type_name = Json::String(name.type_name().into());
            let field = Json::String(field.clone());
            let named = Json::Array(Box::new([type_name, name.id().to_json(), field]));
            (
                Canonical::new(&named).into_string().into_boxed_str(),
                Json::String(from.clone()),
            )
        });
        let texts = Object::by_name(texts.collect());

        (!texts.is_empty()).then(|| Object::new(texts))
    }
}
