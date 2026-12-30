use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::intent::Write;
use crate::movement::Movements;
use crate::proposal::{Door, RoutineProposal};
use crate::routine::{Routine, RoutineCreation};
use crate::rules::entered_lines::EnteredLines;
use crate::time::EpochMillis;
use crate::values::Revision;
use crate::workout::Workout;

// The revision a routine's new name or lines make, which every rule of the intent then reads it at.
pub fn count_revision(write: &Write<Routine>) -> Result<Changes, Refusal> {
    match write {
        Write::Created(routine) => Ok(Changes::new(vec![
            Change::RoutineCounted {
                routine: routine.id().clone(),
                revision: Revision::FIRST,
            },
            Change::RoutineFounded {
                routine: routine.id().clone(),
                line_count: routine.entries().len() as u32,
            },
        ])),
        Write::Changed { stored, joined } => {
            if stored.name() == joined.name() && stored.entries() == joined.entries() {
                return Ok(Changes::default());
            }

            let Some(revision) = stored.revision() else {
                return Err(Refusal::RoutineUncounted(stored.id().clone()));
            };
            Ok(Changes::new(vec![Change::RoutineCounted {
                routine: joined.id().clone(),
                revision: revision.next().map_err(Refusal::RevisionSpent)?,
            }]))
        }
        Write::Ended(_) => Ok(Changes::default()),
    }
}

pub fn found_routine(
    routine: &Routine,
    is_creation_kept: bool,
    movements: &Movements,
) -> Result<Changes, Refusal> {
    routine.name().refuse_blank(RecordRef::Routine(routine.id().clone()))?;
    EnteredLines::new(&[], routine.entries(), movements).refuse_in_routine(routine.id())?;

    if routine.created_door() != Some(Door::Ask) {
        return Ok(Changes::default());
    }
    if is_creation_kept {
        return Err(Refusal::CreationKept(routine.id().clone()));
    }

    let creation = RoutineCreation::new(routine);
    Ok(Changes::new(vec![Change::RoutineCreationKept(creation)]))
}

// A routine that reads otherwise leaves every proposal over it behind, whichever door asked for it.
pub fn rewrite_routine(
    stored: &Routine,
    joined: &Routine,
    is_renamed: bool,
    movements: &Movements,
    proposals: &[&RoutineProposal],
    now: EpochMillis,
) -> Result<Changes, Refusal> {
    if is_renamed {
        joined.name().refuse_blank(RecordRef::Routine(joined.id().clone()))?;
    }
    if stored.entries() != joined.entries() {
        EnteredLines::new(stored.entries(), joined.entries(), movements)
            .refuse_in_routine(joined.id())?;
    }
    if stored.name() == joined.name() && stored.entries() == joined.entries() {
        return Ok(Changes::default());
    }

    let superseded = proposals
        .iter()
        .filter_map(|pending| pending.proposal().superseded(None, now))
        .map(Change::RoutineProposalSettled)
        .collect();
    Ok(Changes::new(superseded))
}

pub fn end_routine(proposals: &[&RoutineProposal], workouts: &[&Workout]) -> Changes {
    let proposals_ended =
        proposals.iter().map(|proposal| Change::RoutineProposalEnded(proposal.id().clone()));
    let workouts_unlinked =
        workouts.iter().map(|workout| Change::WorkoutUnlinked(workout.id().clone()));

    Changes::new(proposals_ended.chain(workouts_unlinked).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, RoutineId, RoutineProposalId, WorkoutId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::{PlanEntry, SetTarget, Targets};
    use crate::proposal::{
        Diff, Proposal, ProposalSource, ProposalState, RoutineIntent, Settlement,
    };
    use crate::values::{HeldLoad, Name};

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

    fn routine(name: &str, entries: Vec<PlanEntry>) -> Routine {
        Routine::new(
            RoutineId::new("routine-1").unwrap(),
            Name::new(name),
            entries,
        )
    }

    fn proposal(id: &str) -> RoutineProposal {
        RoutineProposal::new(
            RoutineId::new("routine-1").unwrap(),
            RoutineIntent::Remove,
            Name::new("Leg day"),
            Proposal::new(
                RoutineProposalId::new(id).unwrap(),
                Diff::new(&[], &[]),
                ProposalSource::new(Door::Ask, None, None, None),
            ),
        )
    }

    #[test]
    fn a_new_routine_begins_at_revision_1_with_the_count_of_its_lines() {
        let created = Write::Created(routine("Leg day", vec![line("squat", 100.0)]));

        assert_eq!(
            count_revision(&created),
            Ok(Changes::new(vec![
                Change::RoutineCounted {
                    routine: RoutineId::new("routine-1").unwrap(),
                    revision: Revision::FIRST,
                },
                Change::RoutineFounded {
                    routine: RoutineId::new("routine-1").unwrap(),
                    line_count: 1,
                },
            ]))
        );
    }

    #[test]
    fn a_revision_counts_a_new_name_or_new_lines_and_no_move() {
        let stored =
            routine("Leg day", vec![line("squat", 100.0)]).with_revision(Revision::new(4).unwrap());
        let changed = |joined: Routine| Write::Changed {
            stored: stored.clone(),
            joined,
        };
        let fifth = Changes::new(vec![Change::RoutineCounted {
            routine: RoutineId::new("routine-1").unwrap(),
            revision: Revision::new(5).unwrap(),
        }]);

        let renamed = changed(stored.clone().with_name(Name::new("Squat day")));
        let rewritten = changed(stored.clone().with_entries(vec![line("squat", 105.0)]));
        let moved = changed(stored.clone().with_position(3));

        assert_eq!(count_revision(&renamed), Ok(fifth.clone()));
        assert_eq!(count_revision(&rewritten), Ok(fifth));
        assert_eq!(count_revision(&moved), Ok(Changes::default()));
    }

    #[test]
    fn a_routine_without_a_count_or_at_the_last_one_takes_no_new_reading() {
        let last = Revision::new(i64::from(*Revision::RANGE.end())).unwrap();
        let uncounted = routine("Leg day", vec![line("squat", 100.0)]);
        let spent = uncounted.clone().with_revision(last);

        let refusals = [uncounted, spent].map(|stored| {
            let joined = stored.clone().with_name(Name::new("Squat day"));
            count_revision(&Write::Changed { stored, joined }).unwrap_err()
        });

        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            ["invalid", "invalid"]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "routine routine-1 has no revision to count from",
                "a revision must be a whole number from 1 to 2147483647, and this one is not",
            ]
        );
    }

    #[test]
    fn a_new_routine_shows_a_name_and_holds_lines_its_movements_can_carry() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let open_line = PlanEntry::new(
            MovementId::new("squat").unwrap(),
            Targets::new(Some(vec![]), None),
        );
        let founded = |name: &str, entries: Vec<PlanEntry>| {
            let refusal = found_routine(&routine(name, entries), false, &movements).unwrap_err();
            (refusal.code(), refusal.to_string())
        };

        assert_eq!(
            founded(" \u{feff}", vec![line("squat", 100.0)]),
            (
                "invalid",
                "the new name of routine routine-1 shows nothing".to_owned()
            )
        );
        assert_eq!(
            founded("Leg day", vec![]),
            (
                "invalid",
                "routine routine-1 would hold no movement".to_owned()
            )
        );
        assert_eq!(
            founded("Leg day", vec![open_line]),
            (
                "invalid",
                "the line of movement squat lists no set; an open line has no list".to_owned()
            )
        );
        assert_eq!(
            founded("Leg day", vec![line("unheard-of", 100.0)]),
            (
                "unknown-exercise",
                "the account has no movement unheard-of".to_owned()
            )
        );
        assert_eq!(
            founded("Leg day", vec![line("squat", 2_000.01)]),
            (
                "invalid",
                "a load lies within 2000 kg either way, and this one does not".to_owned()
            )
        );
        assert_eq!(
            founded("Leg day", vec![line("squat", -5.0)]),
            (
                "invalid",
                "movement squat is loaded with 0 kg or more, and this load is below it".to_owned()
            )
        );
    }

    #[test]
    fn a_routine_coach_makes_keeps_its_creation_once() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let typed = routine("Leg day", vec![line("squat", 100.0)]);
        let asked = typed.clone().with_created_door(Door::Ask);

        assert_eq!(
            found_routine(&typed, false, &movements),
            Ok(Changes::default())
        );
        assert_eq!(
            found_routine(&asked, false, &movements),
            Ok(Changes::new(vec![Change::RoutineCreationKept(
                RoutineCreation::new(&asked)
            )]))
        );

        let refusal = found_routine(&asked, true, &movements).unwrap_err();
        assert_eq!(
            refusal,
            Refusal::CreationKept(RoutineId::new("routine-1").unwrap())
        );
        assert_eq!(refusal.code(), "invalid");
    }

    #[test]
    fn a_routine_that_reads_otherwise_leaves_its_pending_proposals_behind_and_one_that_moves_does_not()
     {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_000_000);
        let stored = routine("Leg day", vec![line("squat", 100.0)]);
        let pending = proposal("proposal-1");
        let settled = proposal("proposal-2");
        let dismissed = settled.proposal().clone().with_state(ProposalState::Dismissed);
        let dismissed = settled.with_proposal(dismissed);
        let rewritten = |joined: &Routine| {
            rewrite_routine(
                &stored,
                joined,
                false,
                &movements,
                &[&pending, &dismissed],
                now,
            )
        };

        assert_eq!(
            rewritten(&stored.clone().with_entries(vec![line("squat", 105.0)])),
            Ok(Changes::new(vec![Change::RoutineProposalSettled(
                Settlement::new(
                    RoutineProposalId::new("proposal-1").unwrap(),
                    ProposalState::Superseded { by: None },
                    now
                )
            )]))
        );
        assert_eq!(
            rewritten(&stored.clone().with_position(3)),
            Ok(Changes::default())
        );
    }

    #[test]
    fn a_routine_keeps_a_blank_name_and_a_load_past_the_bound_until_they_are_written_again() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_000_000);
        let stored = routine(" ", vec![line("squat", 2_500.0)]);
        let extended =
            stored.clone().with_entries(vec![line("squat", 2_500.0), line("squat", 100.0)]);
        let reloaded = stored.clone().with_entries(vec![line("squat", 2_600.0)]);
        let rewritten = |joined: &Routine, is_renamed: bool| {
            rewrite_routine(&stored, joined, is_renamed, &movements, &[], now)
        };

        assert_eq!(rewritten(&extended, false), Ok(Changes::default()));
        assert_eq!(
            rewritten(&stored, true).unwrap_err().to_string(),
            "the new name of routine routine-1 shows nothing"
        );
        assert_eq!(
            rewritten(&reloaded, false).unwrap_err().to_string(),
            "a load lies within 2000 kg either way, and this one does not"
        );
    }

    #[test]
    fn a_routine_s_end_takes_its_proposals_and_frees_its_workouts() {
        let pending = proposal("proposal-1");
        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_800_000_000_000),
        );

        assert_eq!(
            end_routine(&[&pending], &[&workout]),
            Changes::new(vec![
                Change::RoutineProposalEnded(RoutineProposalId::new("proposal-1").unwrap()),
                Change::WorkoutUnlinked(WorkoutId::new("workout-1").unwrap()),
            ])
        );
    }
}
