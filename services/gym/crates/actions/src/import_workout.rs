use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;
use binding::receipts::ReceiptKind;
use domain::commands::import_workout::ImportWorkout;
use domain::commands::log_sets::{LoggedBatch, SetClaim, SetStatus};
use domain::errors::{RecordRef, Refusal};
use domain::ids::{RoutineId, WorkoutId};
use domain::workout::{LoggedSet, Span};

// Logs a workout that is over, whole, once.
pub struct ImportWorkoutAction {
    workout: WorkoutId,
    span: Span,
    routine: Option<RoutineId>,
    sets: Vec<LoggedSet>,
}

impl ImportWorkoutAction {
    pub fn new(
        workout: WorkoutId,
        span: Span,
        routine: Option<RoutineId>,
        sets: Vec<LoggedSet>,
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
        let receipt = account.find_receipt(ReceiptKind::Import, id).await?;
        let held = account.find_named(id).await?;
        let claims = account.find_claims(&self.sets).await?;

        match receipt {
            Some(receipt) if command.is_answered_by(&receipt) => {
                let statuses = claims.iter().map(SetClaim::status).collect();
                let imported = LoggedBatch::new(statuses, &held);
                return Ok(Decided::new(imported, Written::Nothing));
            }
            Some(_) => {
                return Err(Refusal::IdTaken(RecordRef::Workout(self.workout.clone())).into());
            }
            None => {}
        }

        let routine = match &self.routine {
            Some(routine) => Some(account.find_named(routine.as_str()).await?),
            None => None,
        };
        let open = account.find_open_workouts().await?;
        let crossed = account.find_crossed(self.span, &self.workout).await?;
        let now = account.now();
        let performed = self.sets.iter().map(LoggedSet::movement).collect();
        let movements = account.find_movements(&performed).await?;

        let import =
            ImportWorkout::new(self.workout.clone(), self.span, routine, self.sets.clone());
        import.clone().run(&held, &open, &crossed, now)?;
        import.refuse_entered(self.routine.as_ref(), &claims, &movements)?;

        let statuses = vec![SetStatus::Created; self.sets.len()];
        let imported = LoggedBatch::new(statuses, &held);
        Ok(Decided::new(imported, Written::Command(command)))
    }
}
