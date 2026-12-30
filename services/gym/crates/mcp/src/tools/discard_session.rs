use actions::delete_workout::DeleteWorkoutAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::WorkoutId;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;

// `discard_session`: a workout that is over leaves the log for good, with its sets and its link.
pub struct DiscardSession {
    workout: WorkoutId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardedOut {
    deleted: bool,
    session_id: String,
}

impl ToolCall for DiscardSession {
    type Out = DiscardedOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_list_sessions",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("sessionId", WorkoutId::new)?;
        Ok(Self { workout })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<DiscardedOut, Refusal> {
        gym.write(DeleteWorkoutAction::new(self.workout.clone())).await?;

        Ok(DiscardedOut {
            deleted: true,
            session_id: self.workout.as_str().to_owned(),
        })
    }
}
