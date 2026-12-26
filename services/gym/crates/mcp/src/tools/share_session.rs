use actions::reads::Reads;
use actions::share_workout::ShareWorkoutAction;
use actions::writes::Writes;
use product_gym::ids::WorkoutId;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;

// `share_session`: the link a workout is read by, the one that opens now where there is one.
pub struct ShareSession {
    workout: WorkoutId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareOut {
    url: String,
    token: String,
    expires_at: u64,
}

impl ToolCall for ShareSession {
    type Out = ShareOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_share_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("sessionId", WorkoutId::new)?;
        Ok(Self { workout })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<ShareOut, Refusal> {
        let share = gym.write(ShareWorkoutAction::new(self.workout)).await?;

        Ok(ShareOut {
            url: gym.origin().share_url(share.token()),
            token: share.token().as_str().to_owned(),
            expires_at: share.expires_at().millis(),
        })
    }
}
