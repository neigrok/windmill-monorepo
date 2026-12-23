use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use domain::ids::WorkoutId;

// Ends a workout's link, and tells whether there was one that still opened.
pub struct RevokeShareAction(WorkoutId);

impl RevokeShareAction {
    pub fn new(workout: WorkoutId) -> Self {
        Self(workout)
    }
}

impl WriteAction for RevokeShareAction {
    type Answer = bool;

    const NAME: &'static str = "revoke_share";

    async fn decide<A: HeldAccount>(&self, account: &mut A) -> Result<Decided<bool>, Undecided> {
        let now = account.now();
        let share = account.find_share(&self.0).await?;

        account.remove_share(&self.0).await?;
        let was_live = share.is_some_and(|share| share.is_live(now));
        Ok(Decided::new(was_live, Written::Nothing))
    }
}
