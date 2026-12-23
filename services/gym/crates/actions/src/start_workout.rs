use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;
use binding::receipts::{Receipt, ReceiptKind};
use domain::commands::start_workout::{StartAnswer, StartWorkout};
use domain::errors::{RecordRef, Refusal};
use domain::ids::{RoutineId, WorkoutId};
use domain::time::EpochMillis;
use domain::workout::Workout;

// Begins a workout, or answers with the one a start under its id began or the one that is open.
pub struct StartWorkoutAction {
    workout: WorkoutId,
    started_at: EpochMillis,
    routine: Option<RoutineId>,
    joins_open: bool,
}

impl StartWorkoutAction {
    pub fn new(
        workout: WorkoutId,
        started_at: EpochMillis,
        routine: Option<RoutineId>,
        joins_open: bool,
    ) -> Self {
        Self {
            workout,
            started_at,
            routine,
            joins_open,
        }
    }
}

impl WriteAction for StartWorkoutAction {
    type Answer = WorkoutId;

    const NAME: &'static str = "start_workout";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<WorkoutId>, Undecided> {
        let receipt = account.find_receipt(ReceiptKind::Start, self.workout.as_str()).await?;
        let begun = receipt.as_ref().and_then(Receipt::result);
        let begun = begun.and_then(|begun| WorkoutId::new(begun).ok());
        if let Some(begun) = begun {
            let held = account.find_named::<Workout>(begun.as_str()).await?;
            held.standing(RecordRef::Workout(begun.clone()))?;
            return Ok(Decided::new(begun, Written::Nothing));
        }

        let held = account.find_named(self.workout.as_str()).await?;
        let open = account.find_open_workouts().await?;
        let routine = match &self.routine {
            Some(routine) => Some(account.find_named(routine.as_str()).await?),
            None => None,
        };

        let now = account.now();
        let start = StartWorkout::new(
            self.workout.clone(),
            self.started_at,
            routine,
            self.joins_open,
        );
        let started = start.clone().run(&held, &open, now)?;

        match started.answer() {
            StartAnswer::Created(workout) => {
                start.refuse_beginning(self.routine.as_ref(), now)?;
                let command = DoorCommand::Start {
                    workout: self.workout.clone(),
                    started_at: self.started_at,
                    routine: self.routine.clone(),
                    joins_open: self.joins_open,
                };
                Ok(Decided::new(workout.clone(), Written::Command(command)))
            }
            StartAnswer::Joined(workout) | StartAnswer::Standing(workout) => {
                Ok(Decided::new(workout.clone(), Written::Nothing))
            }
            StartAnswer::Deleted(workout) => {
                Err(Refusal::RecordDead(RecordRef::Workout(workout.clone())).into())
            }
        }
    }
}
