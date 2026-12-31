use device_kit::draft::{Draft, RecordWrite};
use product_gym::ids::{RoutineId, WorkoutId};
use product_gym::plan::Plan;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::{Finish, Workout};
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::Refused;
use crate::not_taken::copy::WorkoutCall;
use crate::records::{GymScope, Instant, PlanLines};
use crate::workout::held_workout::HeldWorkout;

// A workout a person begins, after a routine or with nothing planned.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutStart {
    id: WorkoutId,
    started_at: EpochMillis,
    routine: Option<RoutineId>,
}

impl WorkoutStart {
    pub fn new(id: WorkoutId, started_at: EpochMillis, routine: Option<RoutineId>) -> WorkoutStart {
        WorkoutStart {
            id,
            started_at,
            routine,
        }
    }

    // One workout is open at a time. The routine is frozen as it is drawn, and one the phone does not hold leaves no plan, for the account to find.
    pub fn draft(
        &self,
        open: Option<&HeldWorkout>,
        routine: Option<&Routine>,
    ) -> Result<Draft, Refused> {
        if let Some(open) = open {
            return Err(Refused::WorkoutOpen(open.id().clone()));
        }
        if EpochMillis::entered(self.started_at.millis() as i64).is_err() {
            return Err(Refused::WorkoutUndated);
        }

        Ok(WorkoutStart::called(Draft::new(), &self.begun(routine)))
    }

    // The workout as it begins. It names its routine even where the phone does not hold it.
    pub fn begun(&self, routine: Option<&Routine>) -> Workout {
        let workout = Workout::new(self.id.clone(), self.started_at)
            .with_routine(self.routine.clone(), self.routine.clone());

        match routine {
            Some(routine) => {
                let name = routine.name().as_str().to_owned();
                workout.with_plan(Plan::new(name, routine.entries().to_vec()))
            }
            None => workout,
        }
    }

    // Beside what else is written with the start.
    pub fn called(draft: Draft, workout: &Workout) -> Draft {
        let args = ObjectBuilder::new()
            .str("id", workout.id().as_str())
            .json("startedAt", Instant::written(workout.started_at()))
            .bool("joinOpenSession", false);
        let args = match workout.routine() {
            Some(routine) => args.str("routineId", routine.as_str()),
            None => args,
        };

        draft
            .calling(WorkoutCall::START, args.object())
            .predicting(WorkoutStart::predicted(workout))
    }

    // A routine the phone does not hold is the account's to find.
    pub fn predicted(workout: &Workout) -> RecordWrite {
        let id = |routine: Option<&RoutineId>| match routine.filter(|_| workout.plan().is_some()) {
            Some(routine) => Json::String(routine.as_str().into()),
            None => Json::Null,
        };
        let instant = |finish: Option<Finish>| match finish {
            Some(finish) => Instant::written(finish.at()),
            None => Json::Null,
        };
        let closed_by = workout.finish().and_then(|finish| finish.closed_by());
        let closed_by = closed_by.map_or(Json::Null, |closed_by| {
            Json::String(closed_by.name().into())
        });
        let started_at = Instant::written(workout.started_at());
        let plan = workout.plan().map_or(Json::Null, PlanLines::written_plan);

        RecordWrite::create(GymScope::WORKOUT, RecordId::named(workout.id().as_str()))
            .with_value("startedAt", started_at)
            .with_value("finishedAt", instant(workout.finish()))
            .with_value("closedBy", closed_by)
            .with_value("routineId", id(workout.routine()))
            .with_value("historyRoutineId", id(workout.history_routine()))
            .with_value("plan", plan)
            .with_value("displayName", Json::Null)
    }
}
