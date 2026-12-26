use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use product_gym::ids::WorkoutId;

// Ends a workout's link. One that has none is done with already.
pub struct RevokeWorkoutShareAction(WorkoutId);

impl RevokeWorkoutShareAction {
    pub fn new(workout: WorkoutId) -> Self {
        Self(workout)
    }
}

impl WriteAction for RevokeWorkoutShareAction {
    type Answer = ();

    const NAME: &'static str = "revoke_workout_share";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<()>, Undecided> {
        account.remove_share(&self.0).await?;

        Ok(Decided::new((), Written::Nothing))
    }
}
