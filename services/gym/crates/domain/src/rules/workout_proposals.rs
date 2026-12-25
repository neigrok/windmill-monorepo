use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::intent::{Guard, Origin};
use crate::movement::Movements;
use crate::proposal::{Diff, ProposalBase, WorkoutProposal};
use crate::rules::entered_lines::EnteredLines;
use crate::time::EpochMillis;
use crate::workout::LoggedWorkout;

// `rivals` are the workout's other proposals the account held before this one.
pub fn propose_for_workout(
    proposal: &WorkoutProposal,
    origin: Origin,
    guard: Guard,
    workout: Option<&LoggedWorkout>,
    movements: &Movements,
    rivals: &[&WorkoutProposal],
    now: EpochMillis,
) -> Result<Changes, Refusal> {
    let named = RecordRef::Workout(proposal.workout().clone());
    if origin == Origin::Replica && !proposal.proposal().source().is_a_device_s() {
        return Err(Refusal::ProposalSourceForeign);
    }
    if origin == Origin::Replica && guard == Guard::Missing {
        return Err(Refusal::ProposalUnguarded(named));
    }

    let Some(workout) = workout else {
        return Err(Refusal::UnknownRecord(named));
    };
    let Some(plan) = workout.workout().plan() else {
        return Err(Refusal::PlanAbsent(workout.id().clone()));
    };
    if workout.is_closed(now) {
        return Err(Refusal::WorkoutFinished(workout.id().clone()));
    }

    let changes = proposal.proposal().changes();
    let document = changes.document();
    if !WorkoutProposal::LINES.contains(&document.len()) {
        return Err(Refusal::ProposalLines {
            count: document.len(),
            bounds: WorkoutProposal::LINES,
        });
    }
    if Diff::new(plan.entries(), &document) != *changes {
        return Err(Refusal::ProposalDiffers);
    }

    let lines = EnteredLines::new(plan.entries(), &document, movements);
    lines.refuse_empty_schemes()?;
    lines.refuse_unknown_movements()?;
    lines.refuse_added_repeats()?;
    if let Some(movement) = workout.first_logged_change(&document) {
        return Err(Refusal::PlanLogged(movement.clone()));
    }
    lines.refuse_loads_past_bound()?;
    lines.refuse_loads_below_floor()?;

    let change_count = changes.change_count(plan.entries());
    let made = Change::WorkoutProposalMade {
        proposal: proposal.id().clone(),
        base: ProposalBase::new(workout.workout().plan_revision(), change_count),
    };

    let replaced = rivals
        .iter()
        .filter_map(|rival| rival.proposal().replaced_by(proposal.proposal(), now))
        .map(Change::WorkoutProposalSettled);
    Ok(Changes::new([made].into_iter().chain(replaced).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, SetId, WorkoutId, WorkoutProposalId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::{Plan, PlanEntry, SetTarget, Targets};
    use crate::proposal::{Door, Proposal, ProposalSource, ProposalState, Settlement};
    use crate::values::{HeldLoad, Name, Reps, Revision};
    use crate::workout::{ClosedBy, Finish, LoggedSet, Workout};

    fn seeds() -> Seeds {
        let seed = |id: &str| {
            SeedMovement::new(
                MovementId::new(id).unwrap(),
                Name::new(id),
                Pattern::Squat,
                Equipment::Barbell,
                Step::new(2.5).unwrap(),
                None,
            )
        };
        Seeds::new(vec![seed("squat"), seed("press")])
    }

    fn line(movement: &str, kg: f64) -> PlanEntry {
        let target = SetTarget::new(None, Some(HeldLoad::new(kg).unwrap()));
        let targets = Targets::new(Some(vec![target]), None);
        PlanEntry::new(MovementId::new(movement).unwrap(), targets)
    }

    fn base() -> Vec<PlanEntry> {
        vec![line("squat", 100.0), line("press", 50.0)]
    }

    // An open workout with one squat logged a minute in.
    fn workout() -> LoggedWorkout {
        let started_at = EpochMillis::new(1_800_000_000_000);
        let workout = Workout::new(WorkoutId::new("workout-1").unwrap(), started_at)
            .with_plan(Plan::new("Leg day".to_owned(), base()));
        let set = LoggedSet::new(
            SetId::new("set-0001").unwrap(),
            workout.id().clone(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            EpochMillis::new(1_800_000_060_000),
        );
        LoggedWorkout::new(workout, vec![set])
    }

    fn proposal(id: &str, changes: Diff, source: ProposalSource) -> WorkoutProposal {
        WorkoutProposal::new(
            WorkoutId::new("workout-1").unwrap(),
            Proposal::new(WorkoutProposalId::new(id).unwrap(), changes, source),
        )
    }

    fn ask() -> ProposalSource {
        ProposalSource::new(Door::Ask, None, None, None)
    }

    #[test]
    fn a_proposal_takes_the_place_of_a_pending_one_from_its_door_and_connection() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_600_000);
        let agent = |connection: &str| {
            ProposalSource::new(Door::Mcp, Some(connection.to_owned()), None, None)
        };
        let lighter = Diff::new(&base(), &[line("squat", 100.0), line("press", 45.0)]);

        let newer = proposal("proposal-9", lighter.clone(), agent("connection-a"));
        let same_source = proposal("proposal-1", lighter.clone(), agent("connection-a"));
        let other_connection = proposal("proposal-2", lighter.clone(), agent("connection-b"));
        let ask_with_connection =
            ProposalSource::new(Door::Ask, Some("connection-a".to_owned()), None, None);
        let other_door = proposal("proposal-3", lighter, ask_with_connection);

        assert_eq!(
            propose_for_workout(
                &newer,
                Origin::Server,
                Guard::Missing,
                Some(&workout()),
                &movements,
                &[&same_source, &other_connection, &other_door],
                now,
            ),
            Ok(Changes::new(vec![
                Change::WorkoutProposalMade {
                    proposal: WorkoutProposalId::new("proposal-9").unwrap(),
                    base: ProposalBase::new(Revision::FIRST, 1),
                },
                Change::WorkoutProposalSettled(Settlement::new(
                    WorkoutProposalId::new("proposal-1").unwrap(),
                    ProposalState::Superseded {
                        by: Some(WorkoutProposalId::new("proposal-9").unwrap()),
                    },
                    now
                )),
            ]))
        );
    }

    #[test]
    fn a_device_proposes_for_its_own_coach_over_the_plan_of_an_open_workout_it_guards() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_600_000);
        let lighter = Diff::new(&base(), &[line("squat", 100.0)]);
        let own = proposal("proposal-1", lighter.clone(), ask());
        let agent = ProposalSource::new(Door::Ask, None, Some("Agent".to_owned()), None);
        let foreign = proposal("proposal-1", lighter, agent);
        let proposed =
            |proposal: &WorkoutProposal, guard: Guard, workout: Option<&LoggedWorkout>| {
                propose_for_workout(
                    proposal,
                    Origin::Replica,
                    guard,
                    workout,
                    &movements,
                    &[],
                    now,
                )
            };

        let open = workout();
        let planless = LoggedWorkout::new(
            Workout::new(open.id().clone(), open.workout().started_at()),
            vec![],
        );
        let finished = open.clone().with_finish(Finish::new(now, Some(ClosedBy::Finish)));
        assert_eq!(
            proposed(&own, Guard::Held, Some(&open)),
            Ok(Changes::new(vec![Change::WorkoutProposalMade {
                proposal: WorkoutProposalId::new("proposal-1").unwrap(),
                base: ProposalBase::new(Revision::FIRST, 1),
            }]))
        );

        let refusals = [
            proposed(&foreign, Guard::Held, Some(&open)).unwrap_err(),
            proposed(&own, Guard::Missing, None).unwrap_err(),
            proposed(&own, Guard::Held, None).unwrap_err(),
            proposed(&own, Guard::Held, Some(&planless)).unwrap_err(),
            proposed(&own, Guard::Held, Some(&finished)).unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            [
                "invalid",
                "invalid",
                "unknown-record",
                "invalid",
                "session-finished"
            ]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "a device proposes for its own Coach, naming no connection or agent",
                "a device proposes a change to workout workout-1 only under a guard on it",
                "the account holds no workout workout-1",
                "workout workout-1 has no plan to revise, or would be left without one",
                "workout workout-1 is over",
            ]
        );
    }

    #[test]
    fn a_proposed_plan_keeps_what_was_logged_and_enters_lines_an_agent_may_ask_for() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_600_000);
        let workout = workout();
        let refused = |changes: Diff| {
            let proposal = proposal("proposal-1", changes, ask());
            let guard = Guard::Held;
            let standing = Some(&workout);
            propose_for_workout(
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
        let with = |added: Vec<PlanEntry>| {
            let document: Vec<PlanEntry> =
                [line("squat", 100.0)].into_iter().chain(added).collect();
            Diff::new(&base(), &document)
        };
        let no_sets = PlanEntry::new(
            MovementId::new("press").unwrap(),
            Targets::new(Some(vec![]), None),
        );

        let refusals = [
            refused(with(vec![line("press", 50.0); 50])),
            refused(Diff::new(&[], &[line("squat", 100.0)])),
            refused(with(vec![no_sets])),
            refused(with(vec![line("unheard-of", 50.0)])),
            refused(with(vec![line("press", 50.0), line("press", 60.0)])),
            refused(Diff::new(&base(), &[line("squat", 95.0)])),
            refused(with(vec![line("press", 2_000.01)])),
            refused(with(vec![line("press", -5.0)])),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            [
                "invalid",
                "invalid",
                "invalid",
                "unknown-exercise",
                "invalid",
                "plan-logged",
                "invalid",
                "invalid"
            ]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "the proposed document holds 0 to 50 lines, and 51 is not",
                "the proposed changes are not the ones its document makes",
                "the line of movement press lists no set; an open line has no list",
                "the account has no movement unheard-of",
                "the plan would name movement press once more than it did",
                "movement squat has a logged set, so its lines stand",
                "a load lies within 2000 kg either way, and this one does not",
                "movement press is loaded with 0 kg or more, and this load is below it",
            ]
        );
    }
}
