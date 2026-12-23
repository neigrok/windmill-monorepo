use actions::reads::Reads;
use actions::revoke_share::RevokeShareAction;
use actions::writes::Writes;
use domain::ids::WorkoutId;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;

// `revoke_share`: a workout's link opens no more.
pub struct RevokeShare {
    workout: WorkoutId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokedOut {
    revoked: bool,
    session_id: String,
}

impl ToolCall for RevokeShare {
    type Out = RevokedOut;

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
    ) -> Result<RevokedOut, Refusal> {
        let was_live = gym.write(RevokeShareAction::new(self.workout.clone())).await?;
        if !was_live {
            return Err(Refusal::NoLiveLink(self.workout));
        }

        Ok(RevokedOut {
            revoked: true,
            session_id: self.workout.as_str().to_owned(),
        })
    }
}
