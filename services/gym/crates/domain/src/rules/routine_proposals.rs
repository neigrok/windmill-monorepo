use crate::changes::{Change, Changes, ProposalBase};
use crate::errors::{RecordRef, Refusal};
use crate::intent::{Guard, Origin};
use crate::movement::Movements;
use crate::proposal::{Diff, RoutineIntent, RoutineProposal};
use crate::routine::Routine;
use crate::rules::entered_lines::EnteredLines;
use crate::time::EpochMillis;

// `rivals` are the routine's other proposals the account held before this one.
pub fn propose_for_routine(
    proposal: &RoutineProposal,
    origin: Origin,
    guard: Guard,
    routine: Option<&Routine>,
    movements: &Movements,
    rivals: &[&RoutineProposal],
    now: EpochMillis,
) -> Result<Changes, Refusal> {
    if origin == Origin::Replica && !proposal.proposal().source().is_a_device_s() {
        return Err(Refusal::ProposalSourceForeign);
    }

    let named = RecordRef::Routine(proposal.routine().clone());
    let Some(routine) = routine else {
        return Err(Refusal::UnknownRecord(named));
    };
    if origin == Origin::Replica && guard == Guard::Missing {
        return Err(Refusal::ProposalUnguarded(named));
    }

    let changes = proposal.proposal().changes();
    let document = changes.document();
    let lines = EnteredLines::new(routine.entries(), &document, movements);
    let bounds = proposal.intent().line_bounds();
    if !bounds.contains(&document.len()) {
        return Err(Refusal::ProposalLines {
            count: document.len(),
            bounds,
        });
    }
    if proposal.intent() == RoutineIntent::Revise {
        proposal.name().refuse_blank(named)?;
    }
    lines.refuse_empty_schemes()?;
    if Diff::new(routine.entries(), &document) != *changes {
        return Err(Refusal::ProposalDiffers);
    }
    lines.refuse_unknown_movements()?;
    lines.refuse_loads_past_bound()?;
    lines.refuse_loads_below_floor()?;

    let Some(revision) = routine.revision() else {
        return Err(Refusal::RoutineUncounted(routine.id().clone()));
    };
    let line_change_count = changes.change_count(routine.entries());
    let name_change_count = u32::from(routine.name() != proposal.name());
    let made = Change::RoutineProposalMade {
        proposal: proposal.id().clone(),
        base: ProposalBase::new(revision, line_change_count + name_change_count),
        routine_name: routine.name().clone(),
    };

    let replaced = rivals
        .iter()
        .filter_map(|rival| rival.proposal().replaced_by(proposal.proposal(), now))
        .map(Change::RoutineProposalSettled);
    Ok(Changes::new([made].into_iter().chain(replaced).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, RoutineId, RoutineProposalId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::{PlanEntry, SetTarget, Targets};
    use crate::proposal::{Door, Proposal, ProposalSource, ProposalState, Settlement};
    use crate::values::{HeldLoad, Name, Revision};

    fn seeds() -> Seeds {
        Seeds::new(vec![SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )])
    }

    fn line(movement: &str, kg: f64) -> PlanEntry {
        let target = SetTarget::new(None, Some(HeldLoad::new(kg).unwrap()));
        let targets = Targets::new(Some(vec![target]), None);
        PlanEntry::new(MovementId::new(movement).unwrap(), targets)
    }

    fn routine() -> Routine {
        let id = RoutineId::new("routine-1").unwrap();
        Routine::new(id, Name::new("Leg day"), vec![line("squat", 100.0)])
            .with_revision(Revision::new(3).unwrap())
    }

    fn revision(
        id: &str,
        name: &str,
        document: &[PlanEntry],
        source: ProposalSource,
    ) -> RoutineProposal {
        RoutineProposal::new(
            RoutineId::new("routine-1").unwrap(),
            RoutineIntent::Revise,
            Name::new(name),
            Proposal::new(
                RoutineProposalId::new(id).unwrap(),
                Diff::new(routine().entries(), document),
                source,
            ),
        )
    }

    fn agent(connection: &str) -> ProposalSource {
        ProposalSource::new(Door::Mcp, Some(connection.to_owned()), None, None)
    }

    fn ask() -> ProposalSource {
        ProposalSource::new(Door::Ask, None, None, None)
    }

    #[test]
    fn a_proposal_takes_the_place_of_a_pending_one_from_its_door_and_connection() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_000_000);
        let document = [line("squat", 105.0)];

        let newer = revision("proposal-9", "Squat day", &document, agent("connection-a"));
        let same_source = revision("proposal-1", "Leg day", &document, agent("connection-a"));
        let other_connection = revision("proposal-2", "Leg day", &document, agent("connection-b"));
        let ask_with_connection =
            ProposalSource::new(Door::Ask, Some("connection-a".to_owned()), None, None);
        let other_door = revision("proposal-3", "Leg day", &document, ask_with_connection);
        let applied = same_source.proposal().clone().with_state(ProposalState::Applied);
        let settled = same_source.clone().with_proposal(applied);

        assert_eq!(
            propose_for_routine(
                &newer,
                Origin::Server,
                Guard::Missing,
                Some(&routine()),
                &movements,
                &[&same_source, &other_connection, &other_door, &settled],
                now,
            ),
            Ok(Changes::new(vec![
                Change::RoutineProposalMade {
                    proposal: RoutineProposalId::new("proposal-9").unwrap(),
                    base: ProposalBase::new(Revision::new(3).unwrap(), 2),
                    routine_name: Name::new("Leg day"),
                },
                Change::RoutineProposalSettled(Settlement::new(
                    RoutineProposalId::new("proposal-1").unwrap(),
                    ProposalState::Superseded {
                        by: Some(RoutineProposalId::new("proposal-9").unwrap()),
                    },
                    now
                )),
            ]))
        );
    }

    #[test]
    fn a_device_proposes_for_its_own_coach_under_a_guard_on_a_standing_routine() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_000_000);
        let routine = routine();
        let document = [line("squat", 105.0)];
        let own = revision("proposal-1", "Leg day", &document, ask());
        let foreign = revision("proposal-1", "Leg day", &document, agent("connection-a"));
        let proposed = |proposal: &RoutineProposal, guard: Guard, routine: Option<&Routine>| {
            propose_for_routine(
                proposal,
                Origin::Replica,
                guard,
                routine,
                &movements,
                &[],
                now,
            )
        };

        assert_eq!(
            proposed(&own, Guard::Held, Some(&routine)),
            Ok(Changes::new(vec![Change::RoutineProposalMade {
                proposal: RoutineProposalId::new("proposal-1").unwrap(),
                base: ProposalBase::new(Revision::new(3).unwrap(), 1),
                routine_name: Name::new("Leg day"),
            }]))
        );

        let refusals = [
            proposed(&foreign, Guard::Held, Some(&routine)).unwrap_err(),
            proposed(&own, Guard::Held, None).unwrap_err(),
            proposed(&own, Guard::Missing, Some(&routine)).unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            ["invalid", "unknown-record", "invalid"]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "a device proposes for its own Coach, naming no connection or agent",
                "the account holds no routine routine-1",
                "a device proposes a change to routine routine-1 only under a guard on it",
            ]
        );
    }

    #[test]
    fn a_revision_proposes_1_to_50_lines_its_routine_could_hold() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_000_000);
        let routine = routine();
        let refused = |proposal: RoutineProposal| {
            let guard = Guard::Held;
            let standing = Some(&routine);
            propose_for_routine(
                &proposal,
                Origin::Replica,
                guard,
                standing,
                &movements,
                &[],
                now,
            )
            .unwrap_err()
        };
        let no_sets = PlanEntry::new(
            MovementId::new("squat").unwrap(),
            Targets::new(Some(vec![]), None),
        );
        let held_diff = RoutineProposal::new(
            RoutineId::new("routine-1").unwrap(),
            RoutineIntent::Revise,
            Name::new("Leg day"),
            Proposal::new(
                RoutineProposalId::new("proposal-1").unwrap(),
                Diff::new(&[], &[line("squat", 105.0)]),
                ask(),
            ),
        );

        let refusals = [
            refused(revision("proposal-1", "Leg day", &[], ask())),
            refused(revision(
                "proposal-1",
                "Leg day",
                &vec![line("squat", 100.0); 51],
                ask(),
            )),
            refused(revision("proposal-1", " ", &[line("squat", 105.0)], ask())),
            refused(revision("proposal-1", "Leg day", &[no_sets], ask())),
            refused(held_diff),
            refused(revision(
                "proposal-1",
                "Leg day",
                &[line("unheard-of", 50.0)],
                ask(),
            )),
            refused(revision(
                "proposal-1",
                "Leg day",
                &[line("squat", 2_000.01)],
                ask(),
            )),
            refused(revision(
                "proposal-1",
                "Leg day",
                &[line("squat", -5.0)],
                ask(),
            )),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            [
                "invalid",
                "invalid",
                "invalid",
                "invalid",
                "invalid",
                "unknown-exercise",
                "invalid",
                "invalid"
            ]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "the proposed document holds 1 to 50 lines, and 0 is not",
                "the proposed document holds 1 to 50 lines, and 51 is not",
                "the new name of routine routine-1 shows nothing",
                "the line of movement squat lists no set; an open line has no list",
                "the proposed changes are not the ones its document makes",
                "the account has no movement unheard-of",
                "a load lies within 2000 kg either way, and 2000.01 does not",
                "movement squat is loaded with 0 kg or more, and -5 is not",
            ]
        );
    }

    #[test]
    fn a_removal_proposes_no_line_and_a_routine_that_counts_its_revisions() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_000_000);
        let removal = |document: &[PlanEntry]| {
            RoutineProposal::new(
                RoutineId::new("routine-1").unwrap(),
                RoutineIntent::Remove,
                Name::new("Leg day"),
                Proposal::new(
                    RoutineProposalId::new("proposal-1").unwrap(),
                    Diff::new(routine().entries(), document),
                    ask(),
                ),
            )
        };
        let proposed = |proposal: &RoutineProposal, routine: &Routine| {
            let guard = Guard::Held;
            let standing = Some(routine);
            propose_for_routine(
                proposal,
                Origin::Replica,
                guard,
                standing,
                &movements,
                &[],
                now,
            )
        };

        assert_eq!(
            proposed(&removal(&[]), &routine()),
            Ok(Changes::new(vec![Change::RoutineProposalMade {
                proposal: RoutineProposalId::new("proposal-1").unwrap(),
                base: ProposalBase::new(Revision::new(3).unwrap(), 1),
                routine_name: Name::new("Leg day"),
            }]))
        );

        let uncounted = Routine::new(
            RoutineId::new("routine-1").unwrap(),
            Name::new("Leg day"),
            routine().entries().to_vec(),
        );
        assert_eq!(
            proposed(&removal(&[line("squat", 100.0)]), &routine()).unwrap_err().to_string(),
            "the proposed document holds 0 to 0 lines, and 1 is not"
        );
        assert_eq!(
            proposed(&removal(&[]), &uncounted).unwrap_err().to_string(),
            "routine routine-1 has no revision to count from"
        );
    }
}
