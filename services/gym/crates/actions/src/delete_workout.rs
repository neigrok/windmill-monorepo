use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::WorkoutId;
use product_gym::intent::Named;

// Deletes a workout that is over, with its sets and its link. One that is gone already is done with.
pub struct DeleteWorkoutAction(WorkoutId);

impl DeleteWorkoutAction {
    pub fn new(workout: WorkoutId) -> Self {
        Self(workout)
    }
}

impl WriteAction for DeleteWorkoutAction {
    type Answer = ();

    const NAME: &'static str = "delete_workout";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        let now = account.now();

        let written = match account.find_workout(&self.0).await? {
            Named::Alive(workout) if workout.is_closed(now) => {
                Written::Records(vec![DoorWrite::WorkoutEnded(self.0.clone())])
            }
            Named::Alive(_) => return Err(Refusal::WorkoutOpen(self.0.clone()).into()),
            Named::Dead => Written::Nothing,
            Named::Unknown | Named::Foreign => {
                let named = RecordRef::Workout(self.0.clone());
                return Err(Refusal::UnknownRecord(named).into());
            }
        };
        Ok(Decided::new((), written))
    }
}
