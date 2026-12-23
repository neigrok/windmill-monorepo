use std::ops::RangeInclusive;

use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::{RoutineId, RoutineProposalId};
use crate::intent::{Creation, Guard, Named, Origin};
use crate::movement::Movements;
use crate::plan::PlanEntry;
use crate::proposal::{Diff, Proposal, ProposalSource, RoutineIntent, RoutineProposal};
use crate::routine::Routine;
use crate::rules::routine_proposals::propose_for_routine;
use crate::time::EpochMillis;
use crate::values::{EnteredText, Name};

// What an agent would make of a routine: its whole document, under a name or its own, or its removal.
#[derive(Clone, Debug, PartialEq)]
pub enum RoutineAsk {
    Revise {
        name: Option<Name>,
        entries: Vec<PlanEntry>,
    },
    Remove,
}

impl RoutineAsk {
    pub fn revise(name: Option<&str>, entries: Vec<PlanEntry>) -> Result<RoutineAsk, ValueError> {
        Ok(RoutineAsk::Revise {
            name: name.map(Name::entered).transpose()?,
            entries,
        })
    }

    pub fn intent(&self) -> RoutineIntent {
        match self {
            RoutineAsk::Revise { .. } => RoutineIntent::Revise,
            RoutineAsk::Remove => RoutineIntent::Remove,
        }
    }

    pub fn entries(&self) -> &[PlanEntry] {
        match self {
            RoutineAsk::Revise { entries, .. } => entries,
            RoutineAsk::Remove => &[],
        }
    }

    // The name the routine would have over this one: a removal leaves it none.
    pub fn name(&self, base: &Name) -> Name {
        match self {
            RoutineAsk::Revise { name, .. } => name.as_ref().unwrap_or(base).clone(),
            RoutineAsk::Remove => Name::new(""),
        }
    }
}

// A change to a routine an agent proposes, under the id it minted, for the person to apply.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposeRoutine {
    id: RoutineProposalId,
    routine: RoutineId,
    ask: RoutineAsk,
    summary: String,
    source: ProposalSource,
}

impl ProposeRoutine {
    pub const SUMMARY_BYTES: RangeInclusive<usize> = 0..=400;

    pub fn new(
        id: RoutineProposalId,
        routine: RoutineId,
        ask: RoutineAsk,
        summary: Option<&str>,
        source: ProposalSource,
    ) -> Result<ProposeRoutine, ValueError> {
        let summary = EnteredText::new(summary.unwrap_or_default())
            .within_bytes("a proposal's summary", ProposeRoutine::SUMMARY_BYTES)?;

        Ok(ProposeRoutine {
            id,
            routine,
            ask,
            summary: summary.into_text(),
            source,
        })
    }

    pub fn id(&self) -> &RoutineProposalId {
        &self.id
    }

    pub fn routine(&self) -> &RoutineId {
        &self.routine
    }

    pub fn ask(&self) -> &RoutineAsk {
        &self.ask
    }

    // A proposal sent again stands as it was made, whatever became of it or of its routine since.
    pub fn run(
        &self,
        held: &Named<RoutineProposal>,
        routine: &Named<Routine>,
        movements: &Movements,
        rivals: &[&RoutineProposal],
        now: EpochMillis,
    ) -> Result<Creation<RoutineProposal>, Refusal> {
        let named = RecordRef::RoutineProposal(self.id.clone());
        let base_name = held.alive().and_then(RoutineProposal::base_name);
        let base_name = base_name.cloned().unwrap_or_else(|| Name::new(""));
        if held.holds(named, &self.proposal(&base_name, &[]), Self::asks_the_same)? {
            return Ok(Creation::Standing);
        }

        let routine = routine.standing(RecordRef::Routine(self.routine.clone()))?;
        let proposal = self.proposal(routine.name(), routine.entries());
        let change_count = proposal.proposal().changes().change_count(routine.entries());
        if change_count == 0 && proposal.name() == routine.name() {
            return Err(Refusal::ProposalChangesNothing(self.routine.clone()));
        }

        propose_for_routine(
            &proposal,
            Origin::Server,
            Guard::Missing,
            Some(routine),
            movements,
            rivals,
            now,
        )?;
        Ok(Creation::New(proposal))
    }

    pub fn proposal(&self, base_name: &Name, base: &[PlanEntry]) -> RoutineProposal {
        let changes = Diff::new(base, self.ask.entries());
        let proposal = Proposal::new(self.id.clone(), changes, self.source.clone())
            .with_summary(self.summary.clone());

        RoutineProposal::new(
            self.routine.clone(),
            self.ask.intent(),
            self.ask.name(base_name),
            proposal,
        )
    }

    pub fn asks_the_same(held: &RoutineProposal, sent: &RoutineProposal) -> bool {
        held.routine() == sent.routine()
            && held.intent() == sent.intent()
            && held.name() == sent.name()
            && held.proposal().changes().document() == sent.proposal().changes().document()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds};
    use crate::plan::Targets;
    use crate::proposal::Door;
    use crate::values::{RestSeconds, Revision};

    fn line(rest: i64) -> PlanEntry {
        let rest = RestSeconds::new(rest).unwrap();
        PlanEntry::new(
            MovementId::new("bench-press").unwrap(),
            Targets::new(None, Some(rest)),
        )
    }

    fn routine() -> Routine {
        let id = RoutineId::new("push-day-1").unwrap();
        Routine::new(id, Name::new("Push"), vec![line(120)]).with_revision(Revision::FIRST)
    }

    fn propose(ask: RoutineAsk) -> ProposeRoutine {
        let source = ProposalSource::new(Door::Mcp, Some("john-key".to_owned()), None, None);
        ProposeRoutine::new(
            RoutineProposalId::new("proposal-1").unwrap(),
            RoutineId::new("push-day-1").unwrap(),
            ask,
            None,
            source,
        )
        .unwrap()
    }

    fn run(
        proposed: &ProposeRoutine,
        held: &Named<RoutineProposal>,
        routine: &Named<Routine>,
    ) -> Result<Creation<RoutineProposal>, Refusal> {
        let bench = SeedMovement::new(
            MovementId::new("bench-press").unwrap(),
            Name::new("Bench press"),
            Pattern::Press,
            Equipment::Barbell,
            Equipment::Barbell.step(),
            None,
        );
        let seeds = Seeds::new(vec![bench]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        proposed.run(held, routine, &movements, &[], EpochMillis::new(1_000))
    }

    #[test]
    fn a_proposal_that_changes_nothing_is_refused_and_a_rename_alone_is_a_change() {
        let stands = Named::Alive(routine());
        let revise =
            |name: Option<&str>| propose(RoutineAsk::revise(name, vec![line(120)]).unwrap());

        let nothing = Err(Refusal::ProposalChangesNothing(routine().id().clone()));
        assert_eq!(run(&revise(None), &Named::Unknown, &stands), nothing);
        assert_eq!(
            run(&revise(Some("Push")), &Named::Unknown, &stands),
            nothing
        );

        let Ok(Creation::New(made)) = run(&revise(Some("Press")), &Named::Unknown, &stands) else {
            panic!("a rename is proposed");
        };
        assert_eq!(made.name().as_str(), "Press");
    }

    #[test]
    fn a_proposal_sent_again_stands_after_its_routine_is_gone() {
        let heavier = propose(RoutineAsk::revise(None, vec![line(180)]).unwrap());
        let Ok(Creation::New(made)) = run(&heavier, &Named::Unknown, &Named::Alive(routine()))
        else {
            panic!("a new rest is proposed");
        };

        let held = Named::Alive(made.with_base_name(Name::new("Push")));
        assert_eq!(run(&heavier, &held, &Named::Dead), Ok(Creation::Standing));

        let named = RecordRef::RoutineProposal(RoutineProposalId::new("proposal-1").unwrap());
        let lighter = propose(RoutineAsk::revise(None, vec![line(60)]).unwrap());
        for other in [lighter, propose(RoutineAsk::Remove)] {
            let answer = run(&other, &held, &Named::Alive(routine()));
            assert_eq!(answer, Err(Refusal::IdTaken(named.clone())));
        }
    }
}
