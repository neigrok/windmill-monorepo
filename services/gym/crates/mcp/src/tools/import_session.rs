use actions::import_workout::ImportWorkoutAction;
use actions::read_workouts::{ReadWorkoutsAction, WorkoutRead};
use actions::reads::Reads;
use actions::writes::Writes;
use domain::commands::log_sets::LogSets;
use domain::ids::{RoutineId, WorkoutId};
use domain::time::EpochMillis;
use domain::workout::{LoggedSet, Span};
use serde::Serialize;
use service_mcp::arguments::Arguments;
use service_mcp::tools::Effect;

use crate::account_gym::{AccountGym, ToolCall};
use crate::arguments::GymArguments;
use crate::refusals::Refusal;
use crate::shapes::LoggedBatchOut;

// `import_session`: a workout that is over, logged whole.
pub struct ImportSession {
    workout: WorkoutId,
    span: Span,
    routine: Option<RoutineId>,
    sets: Vec<LoggedSet>,
}

#[derive(Serialize)]
pub struct ImportedOut {
    #[serde(flatten)]
    logged: LoggedBatchOut,
    imported: bool,
}

impl ToolCall for ImportSession {
    type Out = ImportedOut;

    const EFFECT: Effect = Effect::Change {
        shown_by: "gym_get_session",
    };

    fn new(arguments: &Arguments<'_>) -> Result<Self, Refusal> {
        let workout = arguments.required_id("id", WorkoutId::new)?;
        let started_at = arguments.required_whole("startedAt", EpochMillis::entered)?;
        let finished_at = arguments.required_whole("finishedAt", EpochMillis::entered)?;
        let routine = arguments.optional_id("routineId", RoutineId::new)?;
        let sets = arguments.logged_sets(&workout, 0..=LogSets::MOST)?;

        Ok(Self {
            workout,
            span: Span::new(started_at, finished_at),
            routine,
            sets,
        })
    }

    async fn answer<R: Reads, W: Writes>(
        self,
        gym: &AccountGym<'_, R, W>,
    ) -> Result<ImportedOut, Refusal> {
        let workout = self.workout.clone();
        let sets = self.sets.clone();
        let import = ImportWorkoutAction::new(self.workout, self.span, self.routine, self.sets);
        let logged = gym.write(import).await?;

        let written = gym.read(ReadWorkoutsAction::written(workout.clone())).await?;
        let stored = written.first().map(WorkoutRead::workout);
        Ok(ImportedOut {
            logged: LoggedBatchOut::new(&workout, &sets, &logged, stored),
            imported: !logged.is_workout_deleted(),
        })
    }
}
