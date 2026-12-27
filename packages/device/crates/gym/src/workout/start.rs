use device_kit::draft::{Draft, RecordWrite};
use product_gym::ids::{RoutineId, WorkoutId};
use product_gym::plan::Plan;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::Workout;
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::Refused;
use crate::records::{GymScope, Instant, PlanLines};
use crate::workout::log::HeldLog;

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
    pub fn draft(&self, log: &HeldLog, routine: Option<&Routine>) -> Result<Draft, Refused> {
        if let Some(open) = log.open() {
            return Err(Refused::WorkoutOpen(open.workout().id().clone()));
        }
        if EpochMillis::entered(self.started_at.millis() as i64).is_err() {
            return Err(Refused::WorkoutUndated);
        }

        let args = ObjectBuilder::new()
            .str("id", self.id.as_str())
            .json("startedAt", Instant::written(self.started_at))
            .bool("joinOpenSession", false);
        let args = match &self.routine {
            Some(routine) => args.str("routineId", routine.as_str()),
            None => args,
        };

        let workout = Workout::new(self.id.clone(), self.started_at);
        let workout = match routine {
            Some(routine) => {
                let name = routine.name().as_str().to_owned();
                let id = Some(routine.id().clone());
                workout
                    .with_routine(id.clone(), id)
                    .with_plan(Plan::new(name, routine.entries().to_vec()))
            }
            None => workout,
        };
        Ok(Draft::new().calling(
            "gym.start",
            args.object(),
            WorkoutStart::predicted(&workout),
        ))
    }

    fn predicted(workout: &Workout) -> RecordWrite {
        let id = |routine: Option<&RoutineId>| match routine {
            Some(routine) => Json::String(routine.as_str().into()),
            None => Json::Null,
        };
        let started_at = Instant::written(workout.started_at());
        let plan = workout.plan().map_or(Json::Null, PlanLines::written_plan);

        RecordWrite::create(GymScope::WORKOUT, RecordId::named(workout.id().as_str()))
            .with_value("startedAt", started_at)
            .with_value("finishedAt", Json::Null)
            .with_value("closedBy", Json::Null)
            .with_value("routineId", id(workout.routine()))
            .with_value("historyRoutineId", id(workout.history_routine()))
            .with_value("plan", plan)
            .with_value("displayName", Json::Null)
    }
}
