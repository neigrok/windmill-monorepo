use std::collections::BTreeSet;
use std::sync::Arc;

use product_gym::commands::apply_proposal::ApplyProposal as ApplyRoutineProposal;
use product_gym::intent::Named;
use product_gym::proposal::{RoutineIntent, RoutineProposal};
use product_gym::routine::Routine;
use sync_server::errors::RuleError;
use sync_server::ports::product::{CommandCall, CommandOutcome, Locked, OwnScope};

use crate::commands::call_args::CallArgs;
use crate::declarations::GymType;
use crate::desk::GymDesk;
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::wire::WireValue;

// `gym.applyProposal`: the lifter takes a change to a routine as it was proposed.
pub struct ApplyProposal<W, C> {
    desk: Arc<GymDesk<W, C>>,
}

impl<W, C> ApplyProposal<W, C> {
    pub fn new(desk: Arc<GymDesk<W, C>>) -> Self {
        Self { desk }
    }

    // One applied is applied, even where it has since died; a repeat is told nothing more.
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
                ReceiptKind::AppliedRoutineProposal,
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

        let changes = ApplyRoutineProposal::new(id.clone())
            .run(&held, routine.alive(), self.desk.now(call))
            .map_err(|refusal| self.desk.refused(refusal))?;
        self.desk
            .add_receipt(
                call.intent().caller(),
                Receipt::applied_routine_proposal(&id),
                locked,
            )
            .await?;

        // A routine that ends is told by the pull, and its proposal ends with it.
        match held.alive().map(RoutineProposal::intent) {
            Some(RoutineIntent::Remove) => {
                Ok(self.desk.answer_with(call, &changes, Vec::new(), &rows))
            }
            Some(RoutineIntent::Revise) | None => Ok(self.desk.answer(call, &changes, &rows)),
        }
    }
}
