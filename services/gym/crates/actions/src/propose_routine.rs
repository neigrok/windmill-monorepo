use std::collections::BTreeMap;

use binding::door::held_account::HeldAccount;
use binding::door::write_action::{Decided, Undecided, WriteAction, Written};
use binding::door::writes::DoorWrite;
use binding::receipts::{Receipt, ReceiptKind};
use product_gym::commands::propose_routine::ProposeRoutine;
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::MovementId;
use product_gym::intent::Named;
use product_gym::plan::PlanEntry;
use product_gym::proposal::{LineChange, RoutineProposal};

// A proposal, and how many sets were ever logged of each movement it would take out of the routine.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposedRoutine {
    proposal: RoutineProposal,
    logged_counts: BTreeMap<MovementId, usize>,
}

impl ProposedRoutine {
    pub fn new(
        proposal: RoutineProposal,
        logged_counts: BTreeMap<MovementId, usize>,
    ) -> ProposedRoutine {
        ProposedRoutine {
            proposal,
            logged_counts,
        }
    }

    pub fn proposal(&self) -> &RoutineProposal {
        &self.proposal
    }

    pub fn logged_count(&self, movement: &MovementId) -> usize {
        self.logged_counts.get(movement).copied().unwrap_or_default()
    }
}

// Puts a change to a routine, or its removal, before the person to apply. Sent again, it answers as it now stands.
pub struct ProposeRoutineAction(ProposeRoutine);

impl ProposeRoutineAction {
    pub fn new(propose: ProposeRoutine) -> Self {
        Self(propose)
    }
}

impl WriteAction for ProposeRoutineAction {
    type Answer = ProposedRoutine;

    const NAME: &'static str = "propose_routine";

    async fn decide<A: HeldAccount>(
        &self,
        account: &mut A,
    ) -> Result<Decided<ProposedRoutine>, Undecided> {
        let propose = &self.0;
        let id = propose.id().as_str();
        let held: Named<RoutineProposal> = account.find_named(id).await?;

        let sent = Receipt::routine_proposal(propose);
        let first = account.find_receipt(ReceiptKind::RoutineProposal, id).await?;
        let (proposal, written) = match first {
            Some(first) => {
                let named = RecordRef::RoutineProposal(propose.id().clone());
                if !first.answers(&sent) {
                    return Err(Refusal::IdTaken(named).into());
                }
                (held.standing(named)?.clone(), Written::Nothing)
            }
            None => {
                let routine = account.find_named(propose.routine().as_str()).await?;
                let planned = propose.ask().entries().iter().map(PlanEntry::movement).collect();
                let now = account.now();
                let movements = account.find_movements(&planned).await?;
                let proposal = propose.run(&held, &routine, &movements, now)?;

                account.add_receipt(sent).await?;
                let write = DoorWrite::RoutineProposal(proposal.clone());
                (proposal, Written::Records(vec![write]))
            }
        };

        let lines = proposal.proposal().changes().lines().iter();
        let removed: Vec<MovementId> = lines
            .filter(|line| line.change() == LineChange::Removed)
            .map(|line| line.movement().clone())
            .collect();
        let logged_counts = account.count_logged(&removed).await?;
        Ok(Decided::new(
            ProposedRoutine::new(proposal, logged_counts),
            written,
        ))
    }
}
