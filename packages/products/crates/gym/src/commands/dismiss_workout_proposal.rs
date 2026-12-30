use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::ids::WorkoutProposalId;
use crate::intent::Named;
use crate::proposal::{Verdict, WorkoutProposal};
use crate::time::EpochMillis;
use crate::workout::LoggedWorkout;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DismissWorkoutProposal {
    id: WorkoutProposalId,
}

impl DismissWorkoutProposal {
    pub fn new(id: WorkoutProposalId) -> DismissWorkoutProposal {
        DismissWorkoutProposal { id }
    }

    // A pending one is turned down whatever became of its workout, which only says why a superseded one was.
    pub fn run(
        self,
        held: &Named<WorkoutProposal>,
        workout: Option<&LoggedWorkout>,
        now: EpochMillis,
    ) -> Result<Changes, Refusal> {
        let dismissed = held.standing(RecordRef::WorkoutProposal(self.id))?;
        let outdated = dismissed.superseded_reason(workout, now);
        let settlement = dismissed.proposal().settle(Verdict::Dismiss, outdated, now)?;

        Ok(Changes::new(
            settlement.into_iter().map(Change::WorkoutProposalSettled).collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::WorkoutId;
    use crate::proposal::{
        Diff, Door, Outdated, Proposal, ProposalSource, ProposalState, Settlement,
    };

    #[test]
    fn a_pending_proposal_is_turned_down_even_where_its_workout_is_gone() {
        let now = EpochMillis::new(1_800_000_000_000);
        let id = WorkoutProposalId::new("proposal-1").unwrap();
        let dismissed = |state: ProposalState<WorkoutProposalId>| {
            let source = ProposalSource::new(Door::Ask, None, None, None);
            let proposal = Proposal::new(id.clone(), Diff::new(&[], &[]), source).with_state(state);
            let workout = WorkoutId::new("workout-1").unwrap();
            let held = Named::Alive(WorkoutProposal::new(workout, proposal));
            DismissWorkoutProposal::new(id.clone()).run(&held, None, now)
        };

        assert_eq!(
            dismissed(ProposalState::Pending),
            Ok(Changes::new(vec![Change::WorkoutProposalSettled(
                Settlement::new(id.clone(), ProposalState::Dismissed, now,)
            )]))
        );
        assert_eq!(dismissed(ProposalState::Dismissed), Ok(Changes::default()));
        assert_eq!(
            dismissed(ProposalState::Superseded { by: None }),
            Err(Refusal::ProposalSuperseded(Outdated::WorkoutFinished))
        );

        let unknown = DismissWorkoutProposal::new(id).run(&Named::Unknown, None, now).unwrap_err();
        assert_eq!(unknown.code(), "unknown-record");
        assert_eq!(
            unknown.to_string(),
            "the account holds no workout proposal proposal-1"
        );
    }
}
