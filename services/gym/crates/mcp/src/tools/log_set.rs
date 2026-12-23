use actions::log_sets::LogSetsAction;
use actions::read_workouts::ReadWorkoutsAction;
use actions::reads::Reads;
use actions::writes::Writes;
use domain::commands::log_sets::LogSets;
use domain::errors::{RecordRef, Refusal as DomainRefusal};
use domain::ids::WorkoutId;
use domain::workout::LoggedSet;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::SetOut;

// `log_set`: one set done, answered as the log keeps it.
pub struct LogSet {
    workout: WorkoutId,
    set: LoggedSet,
}

impl ToolCall for LogSet {
    type Out = SetOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_get_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("sessionId", WorkoutId::new)?;
        let set = arguments.logged_set(&workout)?;
        Ok(Self { workout, set })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<SetOut, Refusal> {
        let id = self.set.id().clone();
        let log = LogSets::new(self.workout.clone(), vec![self.set]);
        let logged = gym.write(LogSetsAction::new(log)).await?;
        if logged.is_workout_deleted() {
            let gone = RecordRef::Workout(self.workout);
            return Err(Refusal::Write(DomainRefusal::RecordDead(gone)));
        }

        let written = gym.read(ReadWorkoutsAction::written(self.workout)).await?;
        let mut stored = written.iter().flat_map(|read| read.workout().sets());
        match stored.find(|set| *set.id() == id) {
            Some(set) => Ok(SetOut::from(set)),
            None => Err(Refusal::Write(DomainRefusal::RecordDead(RecordRef::Set(
                id,
            )))),
        }
    }
}
