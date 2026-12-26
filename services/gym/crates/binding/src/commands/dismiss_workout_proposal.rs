use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::commands::dismiss_workout_proposal::DismissWorkoutProposal as DismissForWorkout;
use product_gym::intent::Named;
use product_gym::proposal::WorkoutProposal;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked};

use crate::commands::call_args::CallArgs;
use crate::declarations::{GymLink, GymType};
use crate::desk::GymDesk;
use crate::wire::WireValue;

// `gym.dismissWorkoutProposal`: the lifter keeps the plan of the workout they are in.
pub struct DismissWorkoutProposal<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> DismissWorkoutProposal<W, C> {
    pub fn new(desk: Arc<GymDesk<W, C>>) -> Self {
        Self { desk }
    }

    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = CallArgs::new(call.args());
        let id = args.required("proposalId", WireValue::workout_proposal_id)?;

        let mut rows = self.desk.rows(call.intent().scope());
        rows.find(
            GymType::WorkoutProposal,
            &BTreeSet::from([id.as_str()]),
            locked,
        )
        .await?;
        let held = rows.named::<WorkoutProposal>(id.as_str())?;
        let workout = match held.alive() {
            Some(proposal) => {
                let workout = BTreeSet::from([proposal.workout().as_str()]);
                rows.find(GymType::Workout, &workout, locked).await?;
                rows.find_linked(GymLink::SetWorkout, &workout, locked).await?;
                rows.logged_workout(proposal.workout())?
            }
            None => Named::Unknown,
        };

        let changes = DismissForWorkout::new(id)
            .run(&held, workout.alive(), self.desk.now(call))
            .map_err(|refusal| self.desk.refused(refusal))?;

        Ok(self.desk.answer(call, &changes, &rows))
    }
}
