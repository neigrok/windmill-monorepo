use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::rules::sets::SetNumbers;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{LoggedSet, LoggedWorkout, NotedSet};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::catalogue::Catalogue;
use crate::errors::Refused;
use crate::records::{GymScope, Instant, Kilograms};
use crate::workout::edit::WorkoutEdit;
use crate::workout::log::HeldLog;
use crate::workout::rack_set::RackSet;
use crate::workout::walk::Walk;

// The sets of a workout, as a person logs, corrects and deletes them.
pub struct SetBook<'l> {
    log: &'l HeldLog,
    catalogue: &'l Catalogue,
}

impl<'l> SetBook<'l> {
    pub fn new(log: &'l HeldLog, catalogue: &'l Catalogue) -> SetBook<'l> {
        SetBook { log, catalogue }
    }

    // Into a workout that is open, or that closed itself no longer ago than the product lets a late set in.
    pub fn log(&self, noted: &NotedSet) -> Result<Draft, Refused> {
        let set = noted.set();
        let standing = self.log.standing(set.workout())?;
        if !self.log.closed(standing.workout()).continues(set.completed_at()) {
            return Err(Refused::WorkoutFinished(set.workout().clone()));
        }

        if self.catalogue.find(set.movement()).is_none() {
            return Err(Refused::UnknownMovement(set.movement().clone()));
        }
        if self.log.drawn().find_set(set.id()).is_some() {
            return Err(Refused::Taken(RecordRef::Set(set.id().clone())));
        }

        let held: Vec<&LoggedSet> = self.log.sets(set.workout()).collect();
        SetNumbers::new(&held).number(set).map_err(|_| Refused::SetNumberSpent)?;
        self.refuse_load(set.movement(), set.load())?;

        let id = RecordId::named(set.id().as_str());
        let created = RecordWrite::create(GymScope::SET, id)
            .with_value("sessionId", Json::String(set.workout().as_str().into()))
            .with_value("exerciseId", Json::String(set.movement().as_str().into()))
            .with_value("weightKg", Kilograms::written(set.load().kg()))
            .with_value("reps", SetBook::written_reps(set.reps()))
            .with_value("note", Json::String(noted.note().into()))
            .with_value("completedAt", Instant::written(set.completed_at()));
        Ok(Draft::new().with(created))
    }

    // None where the set stands so already. A load that is left alone is not judged again.
    pub fn correct(&self, fix: &SetFix) -> Result<Option<Draft>, Refused> {
        let Some(held) = self.log.drawn().find_set(&fix.id) else {
            return Err(Refused::Gone(RecordRef::Set(fix.id.clone())));
        };

        let left = &fix.left;
        let fixed = held.set().clone().with_load(left.load.in_cents()).with_reps(left.reps);
        let stands_so = *held == NotedSet::new(fixed.clone(), left.note.clone());
        if !stands_so && SetValues::from(held) != fix.opened {
            return Err(Refused::Stale(RecordRef::Set(fix.id.clone())));
        }

        let is_reloaded = fixed.load() != held.set().load();
        if is_reloaded {
            self.refuse_load(fixed.movement(), fixed.load())?;
        }

        let mut update = RecordWrite::update(GymScope::SET, RecordId::named(fix.id.as_str()));
        if is_reloaded {
            update = update.with_value("weightKg", Kilograms::written(fixed.load().kg()));
        }
        if fixed.reps() != held.set().reps() {
            update = update.with_value("reps", SetBook::written_reps(fixed.reps()));
        }
        if left.note != held.note() {
            update = update.with_value("note", Json::String(left.note.as_str().into()));
        }
        Ok((!update.is_empty()).then(|| Draft::new().with(update)))
    }

    // One that is not drawn is deleted already.
    pub fn deletion(&self, id: &SetId) -> Option<Draft> {
        self.log.drawn().find_set(id)?;

        let deletion = RecordWrite::delete(GymScope::SET, RecordId::named(id.as_str()));
        Some(Draft::new().with(deletion))
    }

    // Whether its load may be logged for its movement.
    pub fn takes_load(&self, set: &RackSet) -> bool {
        self.refuse_load(set.movement(), set.load()).is_ok()
    }

    fn refuse_load(&self, movement: &MovementId, load: HeldLoad) -> Result<(), Refused> {
        let load = load.in_cents();
        if load.is_past_bound() {
            return Err(Refused::SetLoadBound);
        }

        let movement = self.catalogue.find(movement);
        let takes_assistance = movement.is_none_or(|movement| movement.takes_assistance());
        match load.kg() < 0.0 && !takes_assistance {
            true => Err(Refused::SetLoadFloor),
            false => Ok(()),
        }
    }

    fn written_reps(reps: Reps) -> Json {
        Json::Number(Number::count(u64::from(reps.count())))
    }
}

// What a form shows of a set and a person may change in it. The rest of it no one changes.
#[derive(Clone, Debug, PartialEq)]
pub struct SetValues {
    load: HeldLoad,
    reps: Reps,
    note: String,
}

impl SetValues {
    pub fn new(load: HeldLoad, reps: i64, note: &str) -> Result<SetValues, Refused> {
        Ok(SetValues {
            load,
            reps: Reps::new(reps).map_err(|_| Refused::SetReps)?,
            note: note.to_owned(),
        })
    }
}

impl From<&NotedSet> for SetValues {
    fn from(noted: &NotedSet) -> Self {
        SetValues {
            load: noted.set().load(),
            reps: noted.set().reps(),
            note: noted.note().to_owned(),
        }
    }
}

// A set as its form was opened, beside what the person left there.
#[derive(Clone, Debug, PartialEq)]
pub struct SetFix {
    id: SetId,
    opened: SetValues,
    left: SetValues,
}

impl SetFix {
    pub fn new(id: SetId, opened: SetValues, left: SetValues) -> Result<SetFix, Refused> {
        if !NotedSet::NOTE_BYTES.contains(&left.note.len()) {
            return Err(Refused::SetNote);
        }

        Ok(SetFix { id, opened, left })
    }
}

// The set that waits, as a person logs it, at the moment it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct NewSet {
    set: RackSet,
    moves_on: bool,
}

impl NewSet {
    pub fn new(set: RackSet) -> NewSet {
        NewSet {
            set,
            moves_on: false,
        }
    }

    // Where nobody stands at the rack to turn to the next movement, the walk goes on by itself after the last set its movement waited for.
    pub fn moving_on(self) -> NewSet {
        NewSet {
            moves_on: true,
            ..self
        }
    }

    // A second tap finds that another set waits by now, and logs nothing.
    pub fn draft(
        &self,
        id: SetId,
        workout: &WorkoutId,
        log: &HeldLog,
        catalogue: &Catalogue,
        walk: Walk,
    ) -> Result<Draft, Refused> {
        let standing = log.standing(workout)?;
        let logged = log.stored().logged(standing.workout());
        let set = LoggedSet::new(
            id,
            workout.clone(),
            self.set.movement().clone(),
            self.set.load().in_cents(),
            self.set.reps(),
            logged.next_instant(log.now()),
        );
        let noted = NotedSet::new(set.clone(), String::new());
        let draft = SetBook::new(log, catalogue).log(&noted)?;

        let before = log.drawn().logged(standing.workout());
        if !self.set.waits(&before) {
            return Err(Refused::OtherSet(self.set.movement().clone()));
        }

        let sets = before.sets().iter().cloned().chain([set]).collect();
        let after = LoggedWorkout::new(standing.workout().clone(), sets);
        let shown = walk.beside(&before);
        let left = shown.clone().beside(&after).dialling(None);
        let left = match self.moves_on {
            true => left.moving_on(&after),
            false => left,
        };
        Ok(match left == shown {
            true => draft,
            false => WorkoutEdit::kept(draft, workout, &left),
        })
    }
}
