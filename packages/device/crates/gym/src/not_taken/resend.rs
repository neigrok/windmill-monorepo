use device_kit::draft::{Draft, RecordWrite};
use product_gym::ids::{SetId, WorkoutId};
use product_gym::rules::sets::SetNumbers;
use product_gym::values::SetNumber;
use product_gym::workout::{ClosedBy, Finish, LoggedSet, NotedSet, NotedWorkout, Workout};
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_replica::model::notice::ReadNotice;

use crate::errors::Refused;
use crate::not_taken::copy::{RefusedPart, WorkoutCall};
use crate::not_taken::workouts::{NotTakenWorkout, Place};
use crate::records::{GymScope, Instant, Kilograms};
use crate::workout::held_workout::HeldWorkout;
use crate::workout::log::HeldLog;
use crate::workout::sets::SetBook;
use crate::workout::start::WorkoutStart;

// A workout that was not taken, on its way to the account once more.
pub struct WorkoutResend<'n> {
    not_taken: &'n NotTakenWorkout,
    log: &'n HeldLog,
}

impl<'n> WorkoutResend<'n> {
    pub fn new(not_taken: &'n NotTakenWorkout, log: &'n HeldLog) -> WorkoutResend<'n> {
        WorkoutResend { not_taken, log }
    }

    // None where nothing of it is left to send. The new name is for the workout that sets make apart from theirs, or what a correction is known by.
    pub fn draft(&self, fresh: WorkoutId, ends: bool) -> Result<Option<Draft>, Refused> {
        let held = self.not_taken.held();

        match self.not_taken.place() {
            Place::Own(_) if held.workout().is_open() && !ends => match self.log.open() {
                Some(open) => Err(Refused::WorkoutOpen(open.id().clone())),
                None => Ok(Some(self.begun_beside(Draft::new()))),
            },
            Place::Own(_) => Ok(Some(self.import(held.workout(), held.sets(), self.reads()))),
            Place::Apart => Ok(self.import_apart(fresh, held.sets(), self.reads())),
            Place::Missed(workout) => self.rejoin(workout, fresh),
        }
    }

    // Begun once more under its own name with every set of it, beside what else is written then. Where another workout is open by now, the account refuses it again, and all of it stands together there.
    pub fn begun_beside(&self, draft: Draft) -> Draft {
        let workout = self.not_taken.held().workout();
        let sets = self.not_taken.held().sets().iter();
        let draft = sets.fold(draft, |draft, noted| draft.with(SetBook::created(noted)));

        WorkoutStart::called(draft, workout).letting_go(&self.reads())
    }

    // Finished, all at once. The names of its sets were never taken either.
    fn import(&self, workout: &Workout, sets: &[NotedSet], let_go: Vec<ReadNotice>) -> Draft {
        let last = sets.last().map_or(workout.started_at(), |noted| noted.set().completed_at());
        let finished_at = workout.finish().map_or(last, |finish| finish.at());
        let workout = workout.clone().with_finish(Finish::new(finished_at, Some(ClosedBy::Finish)));

        let sent = sets.iter().map(|noted| WorkoutResend::sent_set(noted).object());
        let args = ObjectBuilder::new()
            .str("id", workout.id().as_str())
            .json("startedAt", Instant::written(workout.started_at()))
            .json("finishedAt", Instant::written(finished_at))
            .json("sets", Json::Array(sent.collect()));
        let args = match workout.routine() {
            Some(routine) => args.str("routineId", routine.as_str()),
            None => args,
        };

        let draft = Draft::new()
            .calling(WorkoutCall::IMPORT, args.object())
            .predicting(WorkoutStart::predicted(&workout));
        let draft = sets.iter().fold(draft, |draft, noted| {
            draft.predicting(SetBook::created(noted))
        });
        draft.letting_go(&let_go)
    }

    fn import_apart(
        &self,
        fresh: WorkoutId,
        sets: &[NotedSet],
        let_go: Vec<ReadNotice>,
    ) -> Option<Draft> {
        let first = sets.first()?.set().completed_at();
        let last = sets.last()?.set().completed_at();
        let held = self.not_taken.held().workout();
        // A person may have given it other times than its sets have.
        let finish = held.finish().filter(|_| *self.not_taken.place() == Place::Apart);
        let (started_at, finished_at) = match finish {
            Some(finish) => (held.started_at(), finish.at()),
            None => (first, last),
        };

        let workout = Workout::new(fresh.clone(), started_at)
            .with_finish(Finish::new(finished_at, Some(ClosedBy::Finish)));
        let moved = sets.iter().map(|noted| {
            let set = noted.set();
            let moved = LoggedSet::new(
                set.id().clone(),
                fresh.clone(),
                set.movement().clone(),
                set.load(),
                set.reps(),
                set.completed_at(),
            );
            NotedSet::new(moved, noted.note().to_owned())
        });
        let moved = NotedWorkout::new(workout, moved.collect());
        Some(self.import(moved.workout(), moved.sets(), let_go))
    }

    // Those that fit the times of their workout go back into it, and what is left goes apart once these are written. What one refusal holds goes one way.
    fn rejoin(&self, workout: &Workout, fresh: WorkoutId) -> Result<Option<Draft>, Refused> {
        let within = self.within(workout);
        if within.is_empty() {
            return Ok(self.import_apart(fresh, self.not_taken.held().sets(), self.reads()));
        }

        let sets = self.sets(&within);
        let let_go: Vec<ReadNotice> = within.iter().map(|part| part.as_read().clone()).collect();
        let draft = match sets.iter().all(|noted| workout.continues(noted.set().completed_at())) {
            true => sets.iter().fold(Draft::new(), |draft, noted| {
                draft.with(SetBook::created(noted))
            }),
            false => self.correction(workout, fresh.as_str(), &sets)?,
        };
        Ok(Some(draft.letting_go(&let_go)))
    }

    // What is left once the others are back in their workout: the sets that no time of it holds.
    pub fn rest_draft(&self, fresh: WorkoutId) -> Option<Draft> {
        let Place::Missed(workout) = self.not_taken.place() else {
            return None;
        };
        let within = self.within(workout);

        match within.is_empty() {
            true => self.import_apart(fresh, self.not_taken.held().sets(), self.reads()),
            false => None,
        }
    }

    // The refusals whose sets all fit the workout. One whose sets were all given up fits.
    fn within(&self, workout: &Workout) -> Vec<&'n RefusedPart> {
        let continues = |noted: &NotedSet| workout.continues(noted.set().completed_at());
        let is_logged_on = self.not_taken.held().sets().iter().all(continues);
        let fits = |noted: &NotedSet| {
            let set = noted.set();
            let span = workout.span();
            is_logged_on
                || span.is_none_or(|span| span.refuse_outside(set.id(), set.completed_at()).is_ok())
        };

        let parts = self.not_taken.parts().iter();
        parts.filter(|part| self.sets(&[*part]).iter().all(fits)).collect()
    }

    // Those that some refusals hold, each once and as it is to be sent.
    fn sets(&self, parts: &[&RefusedPart]) -> Vec<NotedSet> {
        let of_parts = |id: &SetId| {
            let mut sets = parts.iter().flat_map(|part| part.sets());
            sets.any(|noted| noted.set().id() == id)
        };
        let held = self.not_taken.held().sets().iter();

        held.filter(|noted| of_parts(noted.set().id())).cloned().collect()
    }

    // Its times and its name stay as they are, and so do the sets it has.
    fn correction(
        &self,
        workout: &Workout,
        name: &str,
        sets: &[NotedSet],
    ) -> Result<Draft, Refused> {
        let Some(finish) = workout.finish() else {
            unreachable!("a workout that is open takes every set as it is logged");
        };
        let held = self.log.workout(workout.id());
        let there: Vec<&LoggedSet> = held.iter().flat_map(HeldWorkout::sets).collect();
        let mut numbers = SetNumbers::new(&there);
        let mut sent = Vec::new();
        for noted in sets {
            let number: SetNumber =
                numbers.land(noted.set()).map_err(|_| Refused::SetNumberSpent)?;
            let number = Json::Number(Number::count(u64::from(number.count())));
            sent.push(WorkoutResend::sent_set(noted).json("setNumber", number).object());
        }

        let routine_name = match workout.display_name() {
            Some(name) => Json::String(name.into()),
            None => Json::Null,
        };
        let args = ObjectBuilder::new()
            .str("sessionId", workout.id().as_str())
            .str("requestId", name)
            .json("startedAt", Instant::written(workout.started_at()))
            .json("finishedAt", Instant::written(finish.at()))
            .json("routineName", routine_name)
            .json("sets", Json::Array(sent.into()))
            .bool("preserveOtherSets", true);
        let closed_by = Json::String(ClosedBy::Finish.name().into());
        let record = RecordId::named(workout.id().as_str());
        let finished = RecordWrite::update(GymScope::WORKOUT, record)
            .with_value("finishedAt", Instant::written(finish.at()))
            .with_value("closedBy", closed_by);

        let draft = Draft::new().calling(WorkoutCall::CORRECT, args.object()).predicting(finished);
        Ok(sets.iter().fold(draft, |draft, noted| {
            draft.predicting(SetBook::created(noted))
        }))
    }

    fn sent_set(noted: &NotedSet) -> ObjectBuilder {
        let set = noted.set();

        ObjectBuilder::new()
            .str("id", set.id().as_str())
            .str("exerciseId", set.movement().as_str())
            .json("weightKg", Kilograms::written(set.load().kg()))
            .count("reps", u64::from(set.reps().count()))
            .json("completedAt", Instant::written(set.completed_at()))
            .str("note", noted.note())
    }

    fn reads(&self) -> Vec<ReadNotice> {
        self.not_taken.parts().iter().map(|part| part.as_read().clone()).collect()
    }

    // Nothing of it stands anywhere after this.
    pub fn discard(&self) -> Draft {
        Draft::new().letting_go(&self.reads())
    }
}
