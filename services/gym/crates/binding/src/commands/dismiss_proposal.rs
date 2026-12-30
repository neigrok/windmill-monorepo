use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::commands::dismiss_proposal::DismissProposal as DismissRoutineProposal;
use product_gym::intent::Named;
use product_gym::proposal::RoutineProposal;
use product_gym::routine::Routine;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked};

use crate::commands::call_args::CallArgs;
use crate::declarations::GymType;
use crate::desk::GymDesk;
use crate::wire::WireValue;

// `gym.dismissProposal`: the lifter keeps the routine as it is.
pub struct DismissProposal<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> DismissProposal<W, C> {
    pub fn new(desk: Arc<GymDesk<W, C>>) -> Self {
        Self { desk }
    }

    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = CallArgs::new(call.args());
        let id = args.required("proposalId", WireValue::routine_proposal_id)?;

        let mut rows = self.desk.rows(call.intent().scope());
        rows.find(
            GymType::RoutineProposal,
            &BTreeSet::from([id.as_str()]),
            locked,
        )
        .await?;
        let held = rows.named::<RoutineProposal>(id.as_str())?;
        let routine = match held.alive() {
            Some(proposal) => {
                let routine = proposal.routine().as_str();
                rows.find(GymType::Routine, &BTreeSet::from([routine]), locked).await?;
                rows.named::<Routine>(routine)?
            }
            None => Named::Unknown,
        };

        let changes = DismissRoutineProposal::new(id)
            .run(&held, routine.alive(), self.desk.now(call))
            .map_err(|refusal| self.desk.refused(refusal))?;

        Ok(self.desk.answer(call, &changes, &rows))
    }
}
