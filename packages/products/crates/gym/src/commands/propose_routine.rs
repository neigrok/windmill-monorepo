use std::ops::RangeInclusive;

use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::{RoutineId, RoutineProposalId};
use crate::intent::{Guard, Named, Origin};
use crate::movement::Movements;
use crate::plan::PlanEntry;
use crate::proposal::{Diff, Proposal, ProposalSource, RoutineIntent, RoutineProposal};
use crate::routine::Routine;
use crate::rules::routine_proposals::propose_for_routine;
use crate::time::EpochMillis;
use crate::values::{EnteredText, Name, Words};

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
    summary: Words,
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
            summary: summary.into_words(),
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

    pub fn summary(&self) -> &str {
        self.summary.as_str()
    }

    // The proposal as it lands, with what it was made over. The ones it takes the place of are its rule's to settle.
    pub fn run(
        &self,
        held: &Named<RoutineProposal>,
        routine: &Named<Routine>,
        movements: &Movements,
        now: EpochMillis,
    ) -> Result<RoutineProposal, Refusal> {
        held.refuse_taken(RecordRef::RoutineProposal(self.id.clone()))?;
        let routine = routine.standing(RecordRef::Routine(self.routine.clone()))?;

        let proposal = self.proposal(routine);
        let Some(base) = proposal.base(routine) else {
            return Err(Refusal::RoutineUncounted(self.routine.clone()));
        };
        if base.change_count() == 0 {
            let named = RecordRef::Routine(self.routine.clone());
            return Err(Refusal::ProposalChangesNothing(named));
        }

        propose_for_routine(
            &proposal,
            Origin::Server,
            Guard::Missing,
            Some(routine),
            movements,
            &[],
            now,
        )?;
        Ok(proposal.with_base(&base, routine.name().clone()))
    }

    pub fn proposal(&self, routine: &Routine) -> RoutineProposal {
        let changes = Diff::new(routine.entries(), self.ask.entries());
        let proposal = Proposal::new(self.id.clone(), changes, self.source.clone())
            .with_summary(self.summary().to_owned());

        RoutineProposal::new(
            self.routine.clone(),
            self.ask.intent(),
            self.ask.name(routine.name()),
            proposal,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds};
    use crate::plan::Targets;
    use crate::proposal::{Door, ProposalBase};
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

    fn run(proposed: &ProposeRoutine) -> Result<RoutineProposal, Refusal> {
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
        let stands = Named::Alive(routine());
        proposed.run(
            &Named::Unknown,
            &stands,
            &movements,
            EpochMillis::new(1_000),
        )
    }

    #[test]
    fn a_proposal_that_changes_nothing_is_refused_and_a_rename_alone_is_a_change() {
        let revise =
            |name: Option<&str>| propose(RoutineAsk::revise(name, vec![line(120)]).unwrap());

        let nothing = Err(Refusal::ProposalChangesNothing(RecordRef::Routine(
            routine().id().clone(),
        )));
        assert_eq!(run(&revise(None)), nothing);
        assert_eq!(run(&revise(Some("Push"))), nothing);

        let made = run(&revise(Some("Press"))).unwrap();
        let base = ProposalBase::new(Revision::FIRST, 1);
        let expected =
            revise(Some("Press")).proposal(&routine()).with_base(&base, Name::new("Push"));
        assert_eq!(made, expected);
    }
}
