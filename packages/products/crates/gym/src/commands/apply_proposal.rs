use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::ids::RoutineProposalId;
use crate::intent::Named;
use crate::proposal::{Outdated, RoutineIntent, RoutineProposal, Verdict};
use crate::routine::Routine;
use crate::time::EpochMillis;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyProposal {
    id: RoutineProposalId,
}

impl ApplyProposal {
    pub fn new(id: RoutineProposalId) -> ApplyProposal {
        ApplyProposal { id }
    }

    // `routine` is the one the proposal is over, if it stands. One already applied changes nothing more.
    pub fn run(
        self,
        held: &Named<RoutineProposal>,
        routine: Option<&Routine>,
        now: EpochMillis,
    ) -> Result<Changes, Refusal> {
        let applied = held.standing(RecordRef::RoutineProposal(self.id))?;
        let outdated = applied.superseded_reason(routine);
        let Some(settlement) = applied.proposal().settle(Verdict::Apply, outdated, now)? else {
            return Ok(Changes::default());
        };
        if applied.is_behind(routine) {
            return Err(Refusal::ProposalSuperseded(Outdated::RoutineChanged));
        }

        let routine = match applied.intent() {
            RoutineIntent::Remove => Change::RoutineEnded(applied.routine().clone()),
            RoutineIntent::Revise => Change::RoutineRewritten {
                routine: applied.routine().clone(),
                name: applied.name().clone(),
                entries: applied.proposal().changes().document(),
            },
        };
        Ok(Changes::new(vec![
            Change::RoutineProposalSettled(settlement),
            routine,
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, RoutineId};
    use crate::plan::{PlanEntry, Targets};
    use crate::proposal::{Diff, Door, Proposal, ProposalSource, ProposalState, Settlement};
    use crate::values::{Name, Revision};

    fn line(movement: &str) -> PlanEntry {
        PlanEntry::new(MovementId::new(movement).unwrap(), Targets::new(None, None))
    }

    fn routine(revision: i64) -> Routine {
        let id = RoutineId::new("routine-1").unwrap();
        Routine::new(id, Name::new("Leg day"), vec![line("squat")])
            .with_revision(Revision::new(revision).unwrap())
    }

    fn proposal(intent: RoutineIntent, document: &[PlanEntry]) -> RoutineProposal {
        RoutineProposal::new(
            RoutineId::new("routine-1").unwrap(),
            intent,
            Name::new("Squat day"),
            Proposal::new(
                RoutineProposalId::new("proposal-1").unwrap(),
                Diff::new(routine(3).entries(), document),
                ProposalSource::new(Door::Ask, None, None, None),
            )
            .with_base_revision(Revision::new(3).unwrap()),
        )
    }

    fn applied(
        held: Named<RoutineProposal>,
        routine: Option<&Routine>,
    ) -> Result<Changes, Refusal> {
        let now = EpochMillis::new(1_800_000_000_000);
        let id = RoutineProposalId::new("proposal-1").unwrap();
        ApplyProposal::new(id).run(&held, routine, now)
    }

    #[test]
    fn an_applied_proposal_rewrites_or_ends_the_routine_it_was_made_over() {
        let settled = Change::RoutineProposalSettled(Settlement::new(
            RoutineProposalId::new("proposal-1").unwrap(),
            ProposalState::Applied,
            EpochMillis::new(1_800_000_000_000),
        ));
        let document = [line("press"), line("squat")];

        assert_eq!(
            applied(
                Named::Alive(proposal(RoutineIntent::Revise, &document)),
                Some(&routine(3))
            ),
            Ok(Changes::new(vec![
                settled.clone(),
                Change::RoutineRewritten {
                    routine: RoutineId::new("routine-1").unwrap(),
                    name: Name::new("Squat day"),
                    entries: document.to_vec(),
                },
            ]))
        );
        assert_eq!(
            applied(
                Named::Alive(proposal(RoutineIntent::Remove, &[])),
                Some(&routine(3))
            ),
            Ok(Changes::new(vec![
                settled,
                Change::RoutineEnded(RoutineId::new("routine-1").unwrap()),
            ]))
        );
    }

    #[test]
    fn a_proposal_is_applied_once_while_its_routine_reads_as_it_did() {
        let pending = proposal(RoutineIntent::Remove, &[]);
        let in_state = |state: ProposalState<RoutineProposalId>| {
            let proposal = pending.proposal().clone().with_state(state);
            Named::Alive(pending.clone().with_proposal(proposal))
        };
        let standing = routine(3);
        assert_eq!(
            applied(in_state(ProposalState::Applied), Some(&standing)),
            Ok(Changes::default())
        );

        let newer = Some(RoutineProposalId::new("proposal-2").unwrap());
        let refusals = [
            applied(Named::Unknown, Some(&standing)),
            applied(Named::Dead, Some(&standing)),
            applied(in_state(ProposalState::Dismissed), Some(&standing)),
            applied(
                in_state(ProposalState::Superseded { by: newer }),
                Some(&standing),
            ),
            applied(
                in_state(ProposalState::Superseded { by: None }),
                Some(&routine(4)),
            ),
            applied(Named::Alive(pending.clone()), Some(&routine(4))),
            applied(Named::Alive(pending.clone()), None),
        ]
        .map(|answer| answer.unwrap_err());

        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            [
                "unknown-record",
                "record-dead",
                "proposal-settled",
                "proposal-superseded",
                "proposal-superseded",
                "proposal-superseded",
                "proposal-superseded"
            ]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "the account holds no routine proposal proposal-1",
                "routine proposal proposal-1 is deleted",
                "the proposal is already dismissed",
                "the proposal is out of date: replaced",
                "the proposal is out of date: routine-changed",
                "the proposal is out of date: routine-changed",
                "the proposal is out of date: routine-changed",
            ]
        );
    }
}
