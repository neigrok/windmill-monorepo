use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;
use product_gym::commands::finish_workout::FinishWorkout;
use product_gym::errors::RecordRef;
use product_gym::ids::WorkoutId;
use product_gym::time::EpochMillis;
use product_gym::workout::Workout;

// Ends a workout for good. One that was ended by hand already keeps the end it has.
pub struct FinishWorkoutAction {
    workout: WorkoutId,
    finished_at: EpochMillis,
}

impl FinishWorkoutAction {
    pub fn new(workout: WorkoutId, finished_at: EpochMillis) -> Self {
        Self {
            workout,
            finished_at,
        }
    }
}

impl WriteAction for FinishWorkoutAction {
    type Answer = Workout;

    const NAME: &'static str = "finish_workout";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<Workout>, Undecided> {
        let held = account.find_workout(&self.workout).await?;
        let held = held.standing(RecordRef::Workout(self.workout.clone()))?;

        let finish = FinishWorkout::new(self.workout.clone(), self.finished_at).landing(held)?;
        let finished = held.workout().clone().with_finish(finish);
        if held.workout().finish() == Some(finish) {
            return Ok(Decided::new(finished, Written::Nothing));
        }

        self.finished_at.refuse_ahead(account.now())?;
        let command = DoorCommand::Finish {
            workout: self.workout.clone(),
            finished_at: self.finished_at,
        };
        Ok(Decided::new(finished, Written::Command(command)))
    }
}
