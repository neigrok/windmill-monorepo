use actions::finish_workout::FinishWorkoutAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::WorkoutId;
use product_gym::time::EpochMillis;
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
        let finish = FinishWorkoutAction::new(self.workout, self.finished_at);
        let workout = gym.write(finish).await?;
        Ok(SessionOut::from(&workout))
    }
}
