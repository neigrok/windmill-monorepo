use actions::read_workouts::ReadWorkoutsAction;
use actions::reads::Reads;
use actions::start_workout::StartWorkoutAction;
use actions::writes::Writes;
use domain::errors::{RecordRef, Refusal as DomainRefusal};
use domain::ids::{RoutineId, WorkoutId};
use domain::time::EpochMillis;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::SessionOut;

// `start_session`: a workout begins, or the one already open is the answer.
pub struct StartSession {
    workout: WorkoutId,
    started_at: EpochMillis,
    routine: Option<RoutineId>,
    joins_open: bool,
}

impl ToolCall for StartSession {
    type Out = SessionOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_sessions",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        Ok(Self {
            workout: arguments.required_id("id", WorkoutId::new)?,
            started_at: arguments.required_whole("startedAt", EpochMillis::entered)?,
            routine: arguments.optional_id("routineId", RoutineId::new)?,
            joins_open: arguments.optional_bool("joinOpenSession")?.unwrap_or(true),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<SessionOut, Refusal> {
        let start =
            StartWorkoutAction::new(self.workout, self.started_at, self.routine, self.joins_open);
        let workout = gym.write(start).await?;

        let written = gym.read(ReadWorkoutsAction::written(workout.clone())).await?;
        match written.first() {
            Some(read) => Ok(SessionOut::from(read.workout().workout())),
            None => Err(Refusal::Read(DomainRefusal::RecordDead(
                RecordRef::Workout(workout),
            ))),
        }
    }
}
