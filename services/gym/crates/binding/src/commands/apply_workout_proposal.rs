use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::commands::apply_workout_proposal::ApplyWorkoutProposal as ApplyToWorkout;
use product_gym::intent::Named;
use product_gym::proposal::WorkoutProposal;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked, OwnScope};

use crate::commands::call_args::CallArgs;
use crate::declarations::{GymLink, GymType};
use crate::desk::GymDesk;
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::wire::WireValue;

// `gym.applyWorkoutProposal`: the lifter takes a change to the plan of the workout they are in.
pub struct ApplyWorkoutProposal<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> ApplyWorkoutProposal<W, C> {
    pub fn new(desk: Arc<GymDesk<W, C>>) -> Self {
        Self { desk }
    }

    pub async fn find_receipt<T, O>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<Receipt>, RuleError>
    where
        O: OwnScope<T>,
        C: ReceiptTable<T>,
    {
        let id = CallArgs::new(call.args()).required("proposalId", WireValue::text)?;
        self.desk
            .find_receipt(
                call.intent().caller(),
                ReceiptKind::AppliedWorkoutProposal,
                id,
                own,
            )
            .await
    }

    pub async fn run<T, L>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError>
    where
        L: Locked<T>,
        C: ReceiptTable<T>,
    {
        let args = CallArgs::new(call.args());
        let id = args.required("proposalId", WireValue::workout_proposal_id)?;
        let seeds = self.desk.seeds();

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

                let lines = proposal.proposal().changes().lines().iter();
                let planned = lines.map(|line| line.movement()).collect();
                rows.find_movements(&BTreeSet::new(), &planned, seeds, locked).await?;
                rows.logged_workout(proposal.workout())?
            }
            None => Named::Unknown,
        };

        let movements = rows.movements(seeds)?;
        let changes = ApplyToWorkout::new(id.clone())
            .run(&held, workout.alive(), &movements, self.desk.now(call))
            .map_err(|refusal| self.desk.refused(refusal))?;
        self.desk
            .add_receipt(
                call.intent().caller(),
                Receipt::applied_workout_proposal(&id),
                locked,
            )
            .await?;

        Ok(self.desk.answer(call, &changes, &rows))
    }
}
