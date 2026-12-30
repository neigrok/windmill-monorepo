use actions::read_workouts::ReadWorkoutsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::ids::WorkoutId;
use product_gym::reads::receipt::ReadReceipt;
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::{TallyOut, WorkoutOut};

// `get_sessions`: workouts by their ids, in the order asked, and the ids that name none.
pub struct GetSessions {
    asked: Vec<String>,
    reviews: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManySessionsOut {
    sessions: Vec<WorkoutOut>,
    missing_session_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<TallyOut>,
}

impl ToolCall for GetSessions {
    type Out = ManySessionsOut;

    const EFFECT: Effect = Effect::Read;
    const MOST_BYTES: Option<usize> = Some(262_144);

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let asked = arguments.sent_ids("sessionIds")?;
        Ok(Self {
            asked: asked.into_iter().map(str::to_owned).collect(),
            reviews: arguments.optional_bool("review")?.unwrap_or_default(),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<ManySessionsOut, Refusal> {
        let asked = self.asked.iter().filter_map(|id| WorkoutId::new(id).ok()).collect();
        let found = gym.read(ReadWorkoutsAction::new(asked, self.reviews)).await?;

        let mut receipt = ReadReceipt::default();
        for read in &found {
            receipt.saw_whole(read.workout());
        }
        let is_found = |id: &str| found.iter().any(|read| read.workout().id().as_str() == id);
        Ok(ManySessionsOut {
            sessions: found.iter().map(WorkoutOut::from).collect(),
            missing_session_ids: self.asked.iter().filter(|id| !is_found(id)).cloned().collect(),
            read: TallyOut::new(&receipt),
        })
    }
}
