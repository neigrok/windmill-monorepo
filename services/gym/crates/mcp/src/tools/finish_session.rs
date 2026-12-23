use actions::finish_workout::FinishWorkoutAction;
use actions::read_workouts::ReadWorkoutsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use domain::errors::{RecordRef, Refusal as DomainRefusal};
use domain::ids::WorkoutId;
use domain::time::EpochMillis;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::SessionOut;

// `finish_session`: a workout ends for good, answered with the end it keeps.
pub struct FinishSession {
    workout: WorkoutId,
    finished_at: EpochMillis,
}

impl ToolCall for FinishSession {
    type Out = SessionOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_get_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        Ok(Self {
            workout: arguments.required_id("sessionId", WorkoutId::new)?,
            finished_at: arguments.required_whole("finishedAt", EpochMillis::entered)?,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<SessionOut, Refusal> {
        let finish = FinishWorkoutAction::new(self.workout.clone(), self.finished_at);
        gym.write(finish).await?;

        let written = gym.read(ReadWorkoutsAction::written(self.workout.clone())).await?;
        match written.first() {
            Some(read) => Ok(SessionOut::from(read.workout().workout())),
            None => Err(Refusal::Read(DomainRefusal::RecordDead(
                RecordRef::Workout(self.workout),
            ))),
        }
    }
}
