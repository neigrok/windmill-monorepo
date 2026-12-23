use actions::log_sets::LogSetsAction;
use actions::read_workouts::{ReadWorkoutsAction, WorkoutRead};
use actions::reads::Reads;
use actions::writes::Writes;
use domain::commands::log_sets::LogSets as LogSetsCommand;
use domain::ids::WorkoutId;
use domain::workout::LoggedSet;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::LoggedBatchOut;

// `log_sets`: sets done in one workout, all of them or none.
pub struct LogSets {
    workout: WorkoutId,
    sets: Vec<LoggedSet>,
}

impl ToolCall for LogSets {
    type Out = LoggedBatchOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_get_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("sessionId", WorkoutId::new)?;
        let sets = arguments.logged_sets(&workout, 1..=LogSetsCommand::MOST)?;
        Ok(Self { workout, sets })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<LoggedBatchOut, Refusal> {
        let log = LogSetsCommand::new(self.workout.clone(), self.sets.clone());
        let logged = gym.write(LogSetsAction::new(log)).await?;

        let written = gym.read(ReadWorkoutsAction::written(self.workout.clone())).await?;
        let stored = written.first().map(WorkoutRead::workout);
        Ok(LoggedBatchOut::new(
            &self.workout,
            &self.sets,
            &logged,
            stored,
        ))
    }
}
