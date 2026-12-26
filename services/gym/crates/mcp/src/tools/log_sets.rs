use actions::log_sets::LogSetsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::commands::log_sets::LogSets as LogSetsCommand;
use product_gym::ids::WorkoutId;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::LoggedBatchOut;

// `log_sets`: sets done in one workout, all of them or none.
pub struct LogSets {
    log: LogSetsCommand,
}

impl ToolCall for LogSets {
    type Out = LoggedBatchOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_get_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("sessionId", WorkoutId::new)?;
        let sets = arguments.logged_sets(&workout, 1..=LogSetsCommand::MOST)?;
        Ok(Self {
            log: LogSetsCommand::new(workout, sets),
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<LoggedBatchOut, Refusal> {
        let logged = gym.write(LogSetsAction::new(self.log)).await?;
        Ok(LoggedBatchOut::from(&logged))
    }
}
