use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::ids::RoutineProposalId;
use crate::intent::Named;
use crate::proposal::{RoutineProposal, Verdict};
use crate::routine::Routine;
use crate::time::EpochMillis;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DismissProposal {
    id: RoutineProposalId,
}

impl DismissProposal {
    pub fn new(id: RoutineProposalId) -> DismissProposal {
        DismissProposal { id }
    }

    // A pending one is turned down whatever became of its routine, which only says why a superseded one was.
    pub fn run(
        self,
        held: &Named<RoutineProposal>,
        routine: Option<&Routine>,
        now: EpochMillis,
    ) -> Result<Changes, Refusal> {
        let dismissed = held.standing(RecordRef::RoutineProposal(self.id))?;
        let outdated = dismissed.superseded_reason(routine);
        let settlement = dismissed.proposal().settle(Verdict::Dismiss, outdated, now)?;

        Ok(Changes::new(
            settlement.into_iter().map(Change::RoutineProposalSettled).collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::RoutineId;
    use crate::proposal::{
        Diff, Door, Outdated, Proposal, ProposalSource, ProposalState, RoutineIntent, Settlement,
    };
    use crate::values::Name;

    #[test]
    fn a_pending_proposal_is_turned_down_even_where_its_routine_is_gone() {
        let now = EpochMillis::new(1_800_000_000_000);
        let id = RoutineProposalId::new("proposal-1").unwrap();
        let dismissed = |state: ProposalState<RoutineProposalId>| {
            let source = ProposalSource::new(Door::Ask, None, None, None);
            let proposal = Proposal::new(id.clone(), Diff::new(&[], &[]), source).with_state(state);
            let held = Named::Alive(RoutineProposal::new(
                RoutineId::new("routine-1").unwrap(),
                RoutineIntent::Remove,
                Name::new("Leg day"),
                proposal,
            ));
            DismissProposal::new(id.clone()).run(&held, None, now)
        };

        assert_eq!(
            dismissed(ProposalState::Pending),
            Ok(Changes::new(vec![Change::RoutineProposalSettled(
                Settlement::new(id.clone(), ProposalState::Dismissed, now,)
            )]))
        );
        assert_eq!(dismissed(ProposalState::Dismissed), Ok(Changes::default()));
        assert_eq!(
            dismissed(ProposalState::Superseded { by: None }),
            Err(Refusal::ProposalSuperseded(Outdated::RoutineChanged))
        );

        let unknown = DismissProposal::new(id).run(&Named::Unknown, None, now).unwrap_err();
        assert_eq!(unknown.code(), "unknown-record");
        assert_eq!(
            unknown.to_string(),
            "the account holds no routine proposal proposal-1"
        );
    }
}
