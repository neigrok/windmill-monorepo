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
        self.refuse_load(set)?;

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

    // None where it changes nothing. A load that is left alone is not judged again.
    pub fn correct(&self, fix: &SetFix) -> Result<Option<Draft>, Refused> {
        let Some(held) = self.log.drawn().find_set(&fix.id) else {
            return Err(Refused::Gone(RecordRef::Set(fix.id.clone())));
        };

        let fixed = held.set().clone().with_load(fix.load.in_cents()).with_reps(fix.reps);
        let is_reloaded = fixed.load() != held.set().load();
        if is_reloaded {
            self.refuse_load(&fixed)?;
        }

        let mut update = RecordWrite::update(GymScope::SET, RecordId::named(fix.id.as_str()));
        if is_reloaded {
            update = update.with_value("weightKg", Kilograms::written(fixed.load().kg()));
        }
        if fixed.reps() != held.set().reps() {
            update = update.with_value("reps", SetBook::written_reps(fixed.reps()));
        }
        if fix.note != held.note() {
            update = update.with_value("note", Json::String(fix.note.as_str().into()));
        }
        Ok((!update.is_empty()).then(|| Draft::new().with(update)))
    }

    // Held, so it can be undone. One that is not drawn is deleted already.
    pub fn deletion(&self, id: &SetId) -> Option<Draft> {
        self.log.drawn().find_set(id)?;

        let deletion = RecordWrite::delete(GymScope::SET, RecordId::named(id.as_str()));
        Some(Draft::new().with(deletion).held())
    }

    fn refuse_load(&self, set: &LoggedSet) -> Result<(), Refused> {
        let load = set.load().in_cents();
        if load.is_past_bound() {
            return Err(Refused::SetLoadBound);
        }

        let movement = self.catalogue.find(set.movement());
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

// A set as a person left it after correcting it. The rest of it no one changes.
#[derive(Clone, Debug, PartialEq)]
pub struct SetFix {
    id: SetId,
    load: HeldLoad,
    reps: Reps,
    note: String,
}

impl SetFix {
    pub fn new(id: SetId, load: HeldLoad, reps: i64, note: &str) -> Result<SetFix, Refused> {
        if !NotedSet::NOTE_BYTES.contains(&note.len()) {
            return Err(Refused::SetNote);
        }

        Ok(SetFix {
            id,
            load,
            reps: Reps::new(reps).map_err(|_| Refused::SetReps)?,
            note: note.to_owned(),
        })
    }
}

// A set as a person logs it, at the moment it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct NewSet {
    movement: MovementId,
    load: HeldLoad,
    reps: Reps,
}

impl NewSet {
    pub fn new(movement: MovementId, load: HeldLoad, reps: i64) -> Result<NewSet, Refused> {
        Ok(NewSet {
            movement,
            load,
            reps: Reps::new(reps).map_err(|_| Refused::SetReps)?,
        })
    }

    // The walk goes on with it where it was the last one its movement waited for.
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
            self.movement.clone(),
            self.load.in_cents(),
            self.reps,
            logged.next_instant(log.now()),
        );
        let noted = NotedSet::new(set.clone(), String::new());
        let draft = SetBook::new(log, catalogue).log(&noted)?;

        let before = log.drawn().logged(standing.workout());
        let sets = before.sets().iter().cloned().chain([set]).collect();
        let after = LoggedWorkout::new(standing.workout().clone(), sets);
        let shown = walk.beside(&before);
        let moved = shown.clone().beside(&after).moving_on(&after);
        Ok(match moved == shown {
            true => draft,
            false => WorkoutEdit::kept(draft, workout, &moved),
        })
    }
}
