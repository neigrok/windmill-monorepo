use std::collections::{BTreeMap, BTreeSet};

use device_kit::refusals::{Refusal, Refusals, RefusedCall};
use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{LoggedSet, NotedSet};
use sync_core::json::{Json, Object};
use sync_core::record::LifeState;
use sync_replica::model::intent::RecordDelta;
use sync_replica::model::notice::ReadNotice;

use crate::records::GymScope;

// The calls to the account that hold a workout or its sets.
pub struct WorkoutCall;

impl WorkoutCall {
    pub const START: &'static str = "gym.start";
    pub const FINISH: &'static str = "gym.finish";
    pub const IMPORT: &'static str = "gym.importSession";
    pub const CORRECT: &'static str = "gym.correctSession";
}

// How a refused change began its workout.
#[derive(Clone, Debug, PartialEq)]
pub struct Beginning {
    started_at: EpochMillis,
    routine: Option<RoutineId>,
    // Whether it was begun at the rack, and not sent whole.
    is_start: bool,
}

impl Beginning {
    fn new(call: &RefusedCall) -> Option<Beginning> {
        let routine = call.args().get("routineId").and_then(Json::as_str);

        Some(Beginning {
            started_at: WrittenSet::instant(call.args().get("startedAt")?)?,
            routine: routine.and_then(|id| RoutineId::new(id).ok()),
            is_start: call.name() == WorkoutCall::START,
        })
    }

    pub fn started_at(&self) -> EpochMillis {
        self.started_at
    }

    pub fn routine(&self) -> Option<&RoutineId> {
        self.routine.as_ref()
    }

    pub fn is_start(&self) -> bool {
        self.is_start
    }
}

// A set as a refused change made it, each field as it was written last.
#[derive(Default)]
struct WrittenSet {
    values: BTreeMap<Box<str>, Json>,
    is_made: bool,
    is_deleted: bool,
}

impl WrittenSet {
    fn write(&mut self, written: &RecordDelta) {
        self.is_made |= written.creates();
        self.is_deleted = match written.life().map(|life| life.state()) {
            Some(LifeState::Dead) => true,
            Some(LifeState::Alive) => false,
            None => self.is_deleted,
        };

        let registers = written.registers().into_iter();
        self.values.extend(registers.map(|(field, register)| (field, register.value().clone())));
    }

    // One of those that a call names, in the workout it is called for.
    fn called(named: &Json, workout: &WorkoutId) -> WrittenSet {
        let members = named.as_object().map(|named| named.members()).unwrap_or_default();
        let values = members.iter().map(|(field, value)| (field.clone(), value.clone()));
        let workout = Json::String(workout.as_str().into());

        WrittenSet {
            values: Object::by_name(values.chain([("sessionId".into(), workout)]).collect()),
            is_made: true,
            is_deleted: false,
        }
    }

    fn instant(value: &Json) -> Option<EpochMillis> {
        value.as_number()?.safe_count().map(EpochMillis::new)
    }

    fn noted(&self, id: &str) -> Option<NotedSet> {
        let word = |field: &str| self.values.get(field).and_then(Json::as_str);
        let number = |field: &str| self.values.get(field).and_then(Json::as_number);

        let set = LoggedSet::new(
            SetId::new(id).ok()?,
            WorkoutId::new(word("sessionId")?).ok()?,
            MovementId::new(word("exerciseId")?).ok()?,
            HeldLoad::new(number("weightKg")?.get()).ok()?,
            Reps::new(number("reps")?.safe_integer()?).ok()?,
            WrittenSet::instant(self.values.get("completedAt")?)?,
        );
        Some(NotedSet::new(
            set,
            word("note").unwrap_or_default().to_owned(),
        ))
    }
}

// What one refusal holds of a workout.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedPart {
    refusal: Refusal,
    workout: WorkoutId,
    beginning: Option<Beginning>,
    finished_at: Option<EpochMillis>,
    sets: Vec<NotedSet>,
}

impl RefusedPart {
    // None of a refusal that holds no workout and no set, or more than one workout, or a set nobody can read: what is not told here is told as any other change.
    fn new(refusal: &Refusal) -> Option<RefusedPart> {
        let called = |names: &[&str]| {
            let mut calls = refusal.calls().iter().rev();
            calls.find(|call| names.contains(&call.name()))
        };
        let begun = called(&[WorkoutCall::START, WorkoutCall::IMPORT]);
        let finish = called(&[WorkoutCall::FINISH, WorkoutCall::IMPORT]);
        let correction = called(&[WorkoutCall::CORRECT]);

        let named = |call: Option<&RefusedCall>, field: &str| {
            let id = call?.args().get(field)?.as_str()?;
            WorkoutId::new(id).ok()
        };
        let called = named(begun, "id")
            .or_else(|| named(correction, "sessionId"))
            .or_else(|| named(finish, "sessionId"));
        let sets = RefusedPart::written_sets(refusal, called.as_ref())?;

        let mut workouts: BTreeSet<WorkoutId> =
            sets.iter().map(|noted| noted.set().workout().clone()).collect();
        workouts.extend(called);
        let workout = workouts.pop_first().filter(|_| workouts.is_empty())?;

        let finished_at = finish.and_then(|call| call.args().get("finishedAt"));
        Some(RefusedPart {
            refusal: refusal.clone(),
            workout,
            beginning: begun.and_then(Beginning::new),
            finished_at: finished_at.and_then(WrittenSet::instant),
            sets,
        })
    }

    // Those it made and did not delete. None where one of them cannot be read.
    fn written_sets(refusal: &Refusal, called: Option<&WorkoutId>) -> Option<Vec<NotedSet>> {
        let mut written: BTreeMap<Box<str>, WrittenSet> = BTreeMap::new();
        for call in refusal.calls() {
            let named = call.args().get("sets").and_then(Json::as_array).unwrap_or_default();
            for named in named {
                let id = named.get("id")?.as_str()?;
                written.insert(id.into(), WrittenSet::called(named, called?));
            }
        }

        let deltas = refusal.records().iter().map(|record| record.written());
        for delta in deltas.filter(|delta| delta.name().type_name() == GymScope::SET) {
            written.entry(delta.name().id().text()?).or_default().write(delta);
        }

        let made = written.iter().filter(|(_, set)| set.is_made && !set.is_deleted);
        made.map(|(id, set)| set.noted(id)).collect()
    }

    pub fn as_read(&self) -> &ReadNotice {
        self.refusal.as_read()
    }

    pub fn refusal(&self) -> &Refusal {
        &self.refusal
    }

    pub fn sets(&self) -> &[NotedSet] {
        &self.sets
    }
}

// A workout, or the sets that missed theirs, as the refusals hold it: it stands in no record any more, and nowhere but there.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutCopy {
    id: WorkoutId,
    parts: Vec<RefusedPart>,
}

impl WorkoutCopy {
    // Every workout that something of was refused, in the order of the refusals. An end alone, of a workout that nothing else is held of, is no copy.
    pub fn all(refusals: &Refusals) -> Vec<WorkoutCopy> {
        let mut copies: Vec<WorkoutCopy> = Vec::new();
        for part in refusals.all().iter().filter_map(RefusedPart::new) {
            match copies.iter_mut().find(|copy| copy.id == part.workout) {
                Some(copy) => copy.parts.push(part),
                None => copies.push(WorkoutCopy {
                    id: part.workout.clone(),
                    parts: vec![part],
                }),
            }
        }

        copies.retain(|copy| copy.beginning().is_some() || !copy.sets().is_empty());
        copies
    }

    pub fn id(&self) -> &WorkoutId {
        &self.id
    }

    pub fn parts(&self) -> &[RefusedPart] {
        &self.parts
    }

    // None where the workout itself was taken, or refused before.
    pub fn beginning(&self) -> Option<&Beginning> {
        self.parts.iter().rev().find_map(|part| part.beginning.as_ref())
    }

    pub fn finished_at(&self) -> Option<EpochMillis> {
        self.parts.iter().rev().find_map(|part| part.finished_at)
    }

    // In the order they were done.
    pub fn sets(&self) -> Vec<NotedSet> {
        let mut sets: BTreeMap<&SetId, &NotedSet> = BTreeMap::new();
        for noted in self.parts.iter().flat_map(|part| &part.sets) {
            sets.insert(noted.set().id(), noted);
        }

        let mut sets: Vec<NotedSet> = sets.into_values().cloned().collect();
        sets.sort_by(|left, right| left.set().place().cmp(&right.set().place()));
        sets
    }
}
