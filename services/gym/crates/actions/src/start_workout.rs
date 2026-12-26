use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::start_workout::{StartAnswer, StartWorkout};
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::{RoutineId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::workout::Workout;

// Begins a workout, or answers with the open one it joins. Sent again, it answers with that same workout.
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

    pub fn command(&self) -> DoorCommand {
        DoorCommand::Start {
            workout: self.workout.clone(),
            started_at: self.started_at,
            routine: self.routine.clone(),
            joins_open: self.joins_open,
        }
    }
}

impl WriteAction for StartWorkoutAction {
    type Answer = Workout;

    const NAME: &'static str = "start_workout";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<Workout>, Undecided> {
        let id = self.workout.as_str();
        let named = RecordRef::Workout(self.workout.clone());
        let command = self.command();

        let sent = Receipt::start(&self.workout, &command.args());
        if let Some(first) = account.find_receipt(ReceiptKind::Start, id).await? {
            if !first.answers(&sent) {
                return Err(Refusal::IdTaken(named).into());
            }

            let begun = first.came_to(WorkoutId::new)?;
            let held = account.find_named::<Workout>(begun.as_str()).await?;
            let workout = held.standing(RecordRef::Workout(begun))?;
            return Ok(Decided::new(workout.clone(), Written::Nothing));
        }

        let held = account.find_named(id).await?;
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
                Ok(Decided::new(workout.clone(), Written::Command(command)))
            }
            StartAnswer::Joined(workout) => {
                account.add_receipt(sent.with_result(workout.id().as_str())).await?;
                Ok(Decided::new(workout.clone(), Written::Nothing))
            }
            StartAnswer::Standing(_) => Err(Refusal::IdTaken(named).into()),
            StartAnswer::Deleted(_) => Err(Refusal::RecordDead(named).into()),
        }
    }
}
