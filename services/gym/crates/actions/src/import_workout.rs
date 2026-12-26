use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::import_workout::ImportWorkout;
use product_gym::commands::log_sets::LoggedBatch;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::{RoutineId, WorkoutId};
use product_gym::intent::Named;
use product_gym::workout::{NotedSet, Span, Workout};

// Logs a workout that is over, whole, once.
pub struct ImportWorkoutAction {
    workout: WorkoutId,
    span: Span,
    routine: Option<RoutineId>,
    sets: Vec<NotedSet>,
}

impl ImportWorkoutAction {
    pub fn new(
        workout: WorkoutId,
        span: Span,
        routine: Option<RoutineId>,
        sets: Vec<NotedSet>,
    ) -> Self {
        Self {
            workout,
            span,
            routine,
            sets,
        }
    }

    pub fn command(&self) -> DoorCommand {
        DoorCommand::Import {
            workout: self.workout.clone(),
            span: self.span,
            routine: self.routine.clone(),
            sets: self.sets.clone(),
        }
    }
}

impl WriteAction for ImportWorkoutAction {
    type Answer = LoggedBatch;

    const NAME: &'static str = "import_workout";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<LoggedBatch>, Undecided> {
        let id = self.workout.as_str();
        let command = self.command();
        let held: Named<Workout> = account.find_named(id).await?;
        let claims = account.find_claims(&self.sets).await?;

        let sent = Receipt::import(&self.workout, &command.args());
        if let Some(first) = account.find_receipt(ReceiptKind::Import, id).await? {
            if !first.answers(&sent) {
                return Err(Refusal::IdTaken(RecordRef::Workout(self.workout.clone())).into());
            }

            let outcomes = self.sets.iter().zip(&claims);
            let outcomes = outcomes.map(|(noted, claim)| claim.outcome(noted.set().id())).collect();
            let imported = LoggedBatch::new(self.workout.clone(), outcomes, true)
                .with_workout_deleted(held.alive().is_none());
            return Ok(Decided::new(imported, Written::Nothing));
        }

        let routine = match &self.routine {
            Some(routine) => Some(account.find_named(routine.as_str()).await?),
            None => None,
        };
        let open = account.find_open_workouts().await?;
        let crossed = account.find_crossed(self.span, &self.workout).await?;
        let now = account.now();
        let performed = self.sets.iter().map(|noted| noted.set().movement()).collect();
        let movements = account.find_movements(&performed).await?;

        let import =
            ImportWorkout::new(self.workout.clone(), self.span, routine, self.sets.clone());
        import.clone().run(&held, &open, &crossed, now)?;
        import.refuse_entered(self.routine.as_ref(), &claims, &movements)?;

        Ok(Decided::new(import.logged()?, Written::Command(command)))
    }
}
