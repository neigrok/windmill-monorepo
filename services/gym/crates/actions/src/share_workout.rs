use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use product_gym::errors::RecordRef;
use product_gym::ids::WorkoutId;
use product_gym::share::WorkoutShare;
use product_gym::workout::Workout;

// Makes the link a workout is read by. One that still opens is the answer.
pub struct ShareWorkoutAction(WorkoutId);

impl ShareWorkoutAction {
    pub fn new(workout: WorkoutId) -> Self {
        Self(workout)
    }
}

impl WriteAction for ShareWorkoutAction {
    type Answer = WorkoutShare;

    const NAME: &'static str = "share_workout";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<WorkoutShare>, Undecided> {
        let now = account.now();
        let held = account.find_named::<Workout>(self.0.as_str()).await?;
        held.standing(RecordRef::Workout(self.0.clone()))?;

        let share = account.find_share(&self.0).await?;
        if let Some(live) = share.filter(|share| share.is_live(now)) {
            return Ok(Decided::new(live, Written::Nothing));
        }

        let minted = WorkoutShare::minted(self.0.clone(), account.mint_token(), now);
        account.put_share(&minted).await?;
        Ok(Decided::new(minted, Written::Nothing))
    }
}
