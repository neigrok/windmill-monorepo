use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorCommand;
use domain::commands::finish_workout::FinishWorkout;
use domain::ids::WorkoutId;
use domain::time::EpochMillis;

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
    type Answer = ();

    const NAME: &'static str = "finish_workout";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let held = account.find_workout(&self.workout).await?;

        let finish = FinishWorkout::new(self.workout.clone(), self.finished_at);
        if finish.run(&held)?.is_empty() {
            return Ok(Decided::new((), Written::Nothing));
        }

        self.finished_at.refuse_ahead(account.now())?;
        let command = DoorCommand::Finish {
            workout: self.workout.clone(),
            finished_at: self.finished_at,
        };
        Ok(Decided::new((), Written::Command(command)))
    }
}
