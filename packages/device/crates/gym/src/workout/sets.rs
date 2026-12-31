use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::ids::SetId;
use product_gym::rules::sets::SetNumbers;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{LoggedSet, LoggedWorkout, NotedSet};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_core::record::Record;

use crate::catalogue::Catalogue;
use crate::errors::Refused;
use crate::records::{GymScope, GymView, Instant, Kilograms};
use crate::workout::edit::WorkoutEdit;
use crate::workout::held_workout::HeldWorkout;
use crate::workout::rack_set::RackSet;
use crate::workout::walk::Walk;

// The sets of a workout, as a person logs and deletes them.
pub struct SetBook<'w> {
    workout: &'w HeldWorkout,
    catalogue: &'w Catalogue,
    // Asked only whether an id is taken, whichever workout has it.
    drawn: &'w GymView,
}

impl<'w> SetBook<'w> {
    pub fn new(
        workout: &'w HeldWorkout,
        catalogue: &'w Catalogue,
        drawn: &'w GymView,
    ) -> SetBook<'w> {
        SetBook {
            workout,
            catalogue,
            drawn,
        }
    }

    // Into a workout that is open, or that closed itself no longer ago than the product lets a late set in.
    pub fn log(&self, noted: &NotedSet) -> Result<Draft, Refused> {
        let set = noted.set();
        if !self.workout.closed().continues(set.completed_at()) {
            return Err(Refused::WorkoutFinished(set.workout().clone()));
        }

        if self.catalogue.find(set.movement()).is_none() {
            return Err(Refused::UnknownMovement(set.movement().clone()));
        }
        let under_its_id = self.drawn.record(GymScope::SET, set.id().as_str());
        if under_its_id.is_some_and(Record::is_visible) {
            return Err(Refused::Taken(RecordRef::Set(set.id().clone())));
        }

        let held: Vec<&LoggedSet> = self.workout.sets().collect();
        SetNumbers::new(&held).number(set).map_err(|_| Refused::SetNumberSpent)?;
        self.catalogue.refuse_load(set.movement(), set.load())?;

        Ok(Draft::new().with(SetBook::created(noted)))
    }

    pub fn created(noted: &NotedSet) -> RecordWrite {
        let set = noted.set();

        RecordWrite::create(GymScope::SET, RecordId::named(set.id().as_str()))
            .with_value("sessionId", Json::String(set.workout().as_str().into()))
            .with_value("exerciseId", Json::String(set.movement().as_str().into()))
            .with_value("weightKg", Kilograms::written(set.load().kg()))
            .with_value("reps", SetBook::written_reps(set.reps()))
            .with_value("note", Json::String(noted.note().into()))
            .with_value("completedAt", Instant::written(set.completed_at()))
    }

    pub fn deletion(drawn: &NotedSet) -> Draft {
        let id = RecordId::named(drawn.set().id().as_str());

        Draft::new().with(RecordWrite::delete(GymScope::SET, id))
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

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn refuse_note(&self) -> Result<(), Refused> {
        match NotedSet::NOTE_BYTES.contains(&self.note.len()) {
            true => Ok(()),
            false => Err(Refused::SetNote),
        }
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
        left.refuse_note()?;

        Ok(SetFix { id, opened, left })
    }

    pub fn id(&self) -> &SetId {
        &self.id
    }

    // Over the set as it is drawn. None where it stands so already. A load that is left alone is not judged again.
    pub fn draft(
        &self,
        drawn: Option<&NotedSet>,
        catalogue: &Catalogue,
    ) -> Result<Option<Draft>, Refused> {
        let Some(held) = drawn else {
            return Err(Refused::Gone(RecordRef::Set(self.id.clone())));
        };

        let left = &self.left;
        let fixed = held.set().clone().with_load(left.load.in_cents()).with_reps(left.reps);
        let stands_so = *held == NotedSet::new(fixed.clone(), left.note.clone());
        if !stands_so && SetValues::from(held) != self.opened {
            return Err(Refused::Stale(RecordRef::Set(self.id.clone())));
        }

        let is_reloaded = fixed.load() != held.set().load();
        if is_reloaded {
            catalogue.refuse_load(fixed.movement(), fixed.load())?;
        }

        let mut update = RecordWrite::update(GymScope::SET, RecordId::named(self.id.as_str()));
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
    pub fn draft(&self, id: SetId, book: &SetBook<'_>, walk: Walk) -> Result<Draft, Refused> {
        let workout = book.workout;
        let set = LoggedSet::new(
            id,
            workout.id().clone(),
            self.set.movement().clone(),
            self.set.load().in_cents(),
            self.set.reps(),
            workout.logged().next_instant(workout.now()),
        );
        let noted = NotedSet::new(set.clone(), String::new());
        let draft = book.log(&noted)?;

        let before = workout.drawn();
        if !self.set.waits(&before) {
            return Err(Refused::OtherSet(self.set.movement().clone()));
        }

        let sets = before.sets().iter().cloned().chain([set]).collect();
        let after = LoggedWorkout::new(before.workout().clone(), sets);
        let shown = walk.beside(&before);
        let left = shown.clone().beside(&after).dialling(None);
        let left = match self.moves_on {
            true => left.moving_on(&after),
            false => left,
        };
        Ok(match left == shown {
            true => draft,
            false => WorkoutEdit::kept(draft, workout.id(), &left),
        })
    }
}
