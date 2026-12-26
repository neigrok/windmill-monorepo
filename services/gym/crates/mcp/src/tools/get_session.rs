use actions::read_workouts::ReadWorkoutsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::errors::{RecordRef, Refusal as DomainRefusal};
use product_gym::ids::WorkoutId;
use product_gym::reads::receipt::ReadReceipt;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::{TallyOut, WorkoutOut};

// `get_session`: one workout with its sets, and what it came to where that is asked.
pub struct GetSession {
    workout: WorkoutId,
    reviews: bool,
}

#[derive(Serialize)]
pub struct OneSessionOut {
    #[serde(flatten)]
    workout: WorkoutOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<TallyOut>,
}

impl ToolCall for GetSession {
    type Out = OneSessionOut;

    const EFFECT: Effect = Effect::Read;

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        Ok(Self {
            workout: arguments.required_id("sessionId", WorkoutId::new)?,
            reviews: arguments.optional_bool("review")?.unwrap_or_default(),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<OneSessionOut, Refusal> {
        let asked = ReadWorkoutsAction::new(vec![self.workout.clone()], self.reviews);
        let found = gym.read(asked).await?;
        let Some(read) = found.first() else {
            let named = RecordRef::Workout(self.workout);
            return Err(Refusal::Read(DomainRefusal::UnknownRecord(named)));
        };

        let mut receipt = ReadReceipt::default();
        receipt.saw_whole(read.workout());
        Ok(OneSessionOut {
            workout: WorkoutOut::from(read),
            read: TallyOut::new(&receipt),
        })
    }
}
