use actions::log_sets::LogSetsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use product_gym::commands::log_sets::{LogSets, SetOutcome};
use product_gym::errors::{RecordRef, Refusal as DomainRefusal};
use product_gym::ids::WorkoutId;
use product_gym::workout::NotedSet;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::SetOut;

// `log_set`: one set done, answered as the log keeps it.
pub struct LogSet {
    workout: WorkoutId,
    noted: NotedSet,
}

impl ToolCall for LogSet {
    type Out = SetOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_get_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("sessionId", WorkoutId::new)?;
        let noted = arguments.logged_set(&workout)?;
        Ok(Self { workout, noted })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<SetOut, Refusal> {
        let id = self.noted.set().id().clone();
        let log = LogSets::new(self.workout.clone(), vec![self.noted]);
        let logged = gym.write(LogSetsAction::new(log)).await?;

        let gone = match logged.sets().first().and_then(SetOutcome::set) {
            Some(noted) => return Ok(SetOut::from(noted)),
            None if logged.is_workout_deleted() => RecordRef::Workout(self.workout),
            None => RecordRef::Set(id),
        };
        Err(Refusal::Write(DomainRefusal::RecordDead(gone)))
    }
}
