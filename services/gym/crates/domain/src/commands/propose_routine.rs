use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::{MovementId, RoutineId, RoutineProposalId};
use crate::intent::{Guard, Named, Origin};
use crate::movement::Movements;
use crate::plan::PlanEntry;
use crate::proposal::{Diff, Proposal, ProposalSource, RoutineIntent, RoutineProposal};
use crate::routine::Routine;
use crate::rules::routine_proposals::propose_for_routine;
use crate::time::EpochMillis;
use crate::values::{EnteredText, Name, Words};

// What an agent would make of a routine: its whole document, under a name or its own, with the movements it takes out
// named, or its removal.
#[derive(Clone, Debug, PartialEq)]
pub enum RoutineAsk {
    Revise {
        name: Option<Name>,
        entries: Vec<PlanEntry>,
        removes: BTreeSet<MovementId>,
    },
    Remove,
}

impl RoutineAsk {
    pub fn revise(
        name: Option<&str>,
        entries: Vec<PlanEntry>,
        removes: BTreeSet<MovementId>,
    ) -> Result<RoutineAsk, ValueError> {
        Ok(RoutineAsk::Revise {
            name: name.map(Name::entered).transpose()?,
            entries,
            removes,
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

    // A document reads a line it lacks as one taken out, so one that forgot a line would lose it: it takes out the
    // movements its ask names and no other.
    pub fn refuse_unnamed(&self, changes: &Diff) -> Result<(), Refusal> {
        let RoutineAsk::Revise { removes, .. } = self else {
            return Ok(());
        };

        let removed = changes.removed();
        if removed == *removes {
            return Ok(());
        }
        Err(Refusal::ProposalRemovesDiffer {
            unnamed: removed.difference(removes).cloned().collect(),
            kept: removes.difference(&removed).cloned().collect(),
        })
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
            return Err(Refusal::ProposalChangesNothing(self.routine.clone()));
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
        self.ask.refuse_unnamed(proposal.proposal().changes())?;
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

    fn line(movement: &str, rest: i64) -> PlanEntry {
        let rest = RestSeconds::new(rest).unwrap();
        PlanEntry::new(movement_id(movement), Targets::new(None, Some(rest)))
    }

    fn movement_id(movement: &str) -> MovementId {
        MovementId::new(movement).unwrap()
    }

    fn routine() -> Routine {
        let id = RoutineId::new("push-day-1").unwrap();
        let entries = vec![line("bench-press", 120), line("dip", 90)];
        Routine::new(id, Name::new("Push"), entries).with_revision(Revision::FIRST)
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
        let seed = |movement: &str| {
            SeedMovement::new(
                movement_id(movement),
                Name::new(movement),
                Pattern::Press,
                Equipment::Barbell,
                Equipment::Barbell.step(),
                None,
            )
        };
        let seeds = Seeds::new(vec![seed("bench-press"), seed("dip")]);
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
        let revise = |name: Option<&str>| {
            let entries = routine().entries().to_vec();
            propose(RoutineAsk::revise(name, entries, BTreeSet::new()).unwrap())
        };

        let nothing = Err(Refusal::ProposalChangesNothing(routine().id().clone()));
        assert_eq!(run(&revise(None)), nothing);
        assert_eq!(run(&revise(Some("Push"))), nothing);

        let made = run(&revise(Some("Press"))).unwrap();
        let base = ProposalBase::new(Revision::FIRST, 1);
        let expected =
            revise(Some("Press")).proposal(&routine()).with_base(&base, Name::new("Push"));
        assert_eq!(made, expected);
    }

    #[test]
    fn a_line_left_out_is_taken_out_only_where_the_ask_names_its_movement() {
        let heavier = || line("bench-press", 180);
        let revise = |entries: Vec<PlanEntry>, removes: &[&str]| {
            let removes = removes.iter().map(|movement| movement_id(movement)).collect();
            run(&propose(
                RoutineAsk::revise(None, entries, removes).unwrap(),
            ))
        };

        let made = revise(vec![heavier()], &["dip"]).unwrap();
        assert_eq!(
            made.proposal().changes().removed(),
            BTreeSet::from([movement_id("dip")])
        );

        let refused = [
            revise(vec![heavier()], &[]),
            revise(vec![heavier(), line("dip", 90)], &["dip"]),
            revise(vec![heavier()], &["bench-press"]),
        ];
        assert_eq!(
            refused.map(|answer| answer.unwrap_err().to_string()),
            [
                "the proposal leaves out dip, which it does not name as removed",
                "the proposal names as removed dip, which it does not take out",
                "the proposal leaves out dip, which it does not name as removed, and names as removed bench-press, which \
                 it does not take out",
            ]
        );
    }
}
