use crate::changes::{Change, Changes};
use crate::errors::Refusal;
use crate::intent::{Guard, Maker, Origin};
use crate::movement::Movements;
use crate::proposal::WorkoutProposal;
use crate::rules::entered_lines::EnteredLines;
use crate::time::EpochMillis;
use crate::workout::{LoggedWorkout, Workout};

pub fn refuse_sent_workout(workout: &Workout, maker: Maker) -> Result<(), Refusal> {
    match maker {
        Maker::Delta | Maker::DeltaAndCommand => Err(Refusal::WorkoutSent(workout.id().clone())),
        Maker::Command => Ok(()),
    }
}

// An open workout someone may still be logging into is finished first, not deleted.
pub fn end_workout(
    workout: &LoggedWorkout,
    proposals: &[&WorkoutProposal],
    now: EpochMillis,
) -> Result<Changes, Refusal> {
    if !workout.is_closed(now) {
        return Err(Refusal::WorkoutOpen(workout.id().clone()));
    }

    let sets_ended = workout.sets().iter().map(|set| Change::SetEnded(set.id().clone()));
    let proposals_ended =
        proposals.iter().map(|proposal| Change::WorkoutProposalEnded(proposal.id().clone()));
    Ok(Changes::new(sets_ended.chain(proposals_ended).collect()))
}

// A lifter's own rewrite of the plan of the workout they are in, which no floor holds: they are the one lifting.
pub fn refuse_sent_plan(
    stored: &LoggedWorkout,
    joined: &Workout,
    origin: Origin,
    guard: Guard,
    movements: &Movements,
    now: EpochMillis,
) -> Result<(), Refusal> {
    let id = joined.id();
    if origin == Origin::Replica && guard == Guard::Missing {
        return Err(Refusal::PlanUnguarded(id.clone()));
    }

    let (Some(held), Some(sent)) = (stored.workout().plan(), joined.plan()) else {
        return Err(Refusal::PlanAbsent(id.clone()));
    };
    if held.routine_name() != sent.routine_name() {
        return Err(Refusal::PlanRenamed {
            held: held.routine_name().to_owned(),
            sent: sent.routine_name().to_owned(),
        });
    }
    if stored.is_closed(now) {
        return Err(Refusal::WorkoutFinished(id.clone()));
    }

    let lines = EnteredLines::new(held.entries(), sent.entries(), movements);
    lines.refuse_empty_schemes()?;
    lines.refuse_unknown_movements()?;
    lines.refuse_added_repeats()?;
    lines.refuse_loads_past_bound()
}

// A plan that reads otherwise, whoever rewrote it, keeps what was logged and leaves every proposal over it behind.
pub fn revise_plan(
    stored: &LoggedWorkout,
    joined: &Workout,
    proposals: &[&WorkoutProposal],
    now: EpochMillis,
) -> Result<Changes, Refusal> {
    if stored.workout().plan() == joined.plan() {
        return Ok(Changes::default());
    }
    if let Some(movement) = stored.first_logged_change(joined.planned()) {
        return Err(Refusal::PlanLogged(movement.clone()));
    }

    let revision = stored.workout().plan_revision().next().map_err(Refusal::RevisionSpent)?;
    let revised = Change::PlanRevised {
        workout: joined.id().clone(),
        revision,
    };
    let superseded = proposals
        .iter()
        .filter_map(|pending| pending.proposal().superseded(None, now))
        .map(Change::WorkoutProposalSettled);
    Ok(Changes::new(
        [revised].into_iter().chain(superseded).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, SetId, WorkoutId, WorkoutProposalId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::{Plan, PlanEntry, SetTarget, Targets};
    use crate::proposal::{Diff, Door, Proposal, ProposalSource, ProposalState, Settlement};
    use crate::values::{HeldLoad, Name, Reps, Revision};
    use crate::workout::{ClosedBy, Finish, LoggedSet};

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

    fn planned(entries: Vec<PlanEntry>) -> Workout {
        let started_at = EpochMillis::new(1_800_000_000_000);
        Workout::new(WorkoutId::new("workout-1").unwrap(), started_at)
            .with_plan(Plan::new("Leg day".to_owned(), entries))
    }

    // The workout with one squat logged a minute in.
    fn logged(workout: Workout) -> LoggedWorkout {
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

    fn proposal(id: &str) -> WorkoutProposal {
        WorkoutProposal::new(
            WorkoutId::new("workout-1").unwrap(),
            Proposal::new(
                WorkoutProposalId::new(id).unwrap(),
                Diff::new(&[], &[]),
                ProposalSource::new(Door::Ask, None, None, None),
            ),
        )
    }

    #[test]
    fn a_workout_begins_by_its_command_alone() {
        let workout = planned(vec![]);
        assert_eq!(refuse_sent_workout(&workout, Maker::Command), Ok(()));

        assert_eq!(
            refuse_sent_workout(&workout, Maker::DeltaAndCommand),
            Err(Refusal::WorkoutSent(WorkoutId::new("workout-1").unwrap()))
        );

        let refusal = refuse_sent_workout(&workout, Maker::Delta).unwrap_err();
        assert_eq!(refusal.code(), "invalid");
        assert_eq!(
            refusal.to_string(),
            "workout workout-1 is started or imported by its command, never sent"
        );
    }

    #[test]
    fn a_workout_s_end_takes_its_sets_and_proposals_once_it_is_over_or_stale() {
        let pending = proposal("proposal-1");
        let open = logged(planned(vec![]));
        let stale_at = EpochMillis::new(1_800_000_060_000).after(Workout::STALE_AFTER);
        let ended =
            |workout: &LoggedWorkout, now: EpochMillis| end_workout(workout, &[&pending], now);
        let taken = Changes::new(vec![
            Change::SetEnded(SetId::new("set-0001").unwrap()),
            Change::WorkoutProposalEnded(WorkoutProposalId::new("proposal-1").unwrap()),
        ]);

        let finished = open.clone().with_finish(Finish::new(
            EpochMillis::new(1_800_000_120_000),
            Some(ClosedBy::Finish),
        ));
        assert_eq!(
            ended(&finished, EpochMillis::new(1_800_000_120_000)),
            Ok(taken.clone())
        );
        assert_eq!(ended(&open, stale_at), Ok(taken));

        let refusal = ended(&open, EpochMillis::new(stale_at.millis() - 1)).unwrap_err();
        assert_eq!(refusal.code(), "session-open");
        assert_eq!(refusal.to_string(), "workout workout-1 is open");
    }

    #[test]
    fn a_lifter_s_own_plan_keeps_its_routine_name_and_enters_known_lines() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let now = EpochMillis::new(1_800_000_600_000);
        let stored = logged(planned(vec![line("squat", 100.0), line("press", 50.0)]));
        let sent = |joined: &Workout| {
            refuse_sent_plan(
                &stored,
                joined,
                Origin::Replica,
                Guard::Held,
                &movements,
                now,
            )
        };

        let assisted = planned(vec![line("squat", 100.0), line("press", -20.0)]);
        assert_eq!(sent(&assisted), Ok(()));

        let renamed = stored
            .workout()
            .clone()
            .with_plan(Plan::new("Push day".to_owned(), vec![line("squat", 100.0)]));
        let no_sets = PlanEntry::new(
            MovementId::new("press").unwrap(),
            Targets::new(Some(vec![]), None),
        );
        let refusals = [
            sent(&Workout::new(assisted.id().clone(), assisted.started_at())).unwrap_err(),
            sent(&renamed).unwrap_err(),
            sent(&planned(vec![line("squat", 100.0), no_sets])).unwrap_err(),
            sent(&planned(vec![line("unheard-of", 50.0)])).unwrap_err(),
            sent(&planned(vec![line("press", 50.0), line("press", 60.0)])).unwrap_err(),
            sent(&planned(vec![line("press", 2_000.01)])).unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            [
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
                "workout workout-1 has no plan to revise, or would be left without one",
                "a plan keeps its routine name \"Leg day\", and \"Push day\" is another",
                "the line of movement press lists no set; an open line has no list",
                "the account has no movement unheard-of",
                "the plan would name movement press once more than it did",
                "a load lies within 2000 kg either way, and 2000.01 does not",
            ]
        );
    }

    #[test]
    fn a_device_revises_the_plan_of_an_open_workout_under_a_guard() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let stored = logged(planned(vec![line("squat", 100.0)]));
        let joined = planned(vec![line("squat", 100.0), line("press", 50.0)]);
        let now = EpochMillis::new(1_800_000_600_000);
        let sent = |origin: Origin, guard: Guard, now: EpochMillis| {
            refuse_sent_plan(&stored, &joined, origin, guard, &movements, now)
        };

        assert_eq!(sent(Origin::Server, Guard::Missing, now), Ok(()));

        let unguarded = sent(Origin::Replica, Guard::Missing, now).unwrap_err();
        assert_eq!(unguarded.code(), "invalid");
        assert_eq!(
            unguarded.to_string(),
            "a device revises the plan of workout workout-1 only under a guard on it"
        );

        let stale_at = EpochMillis::new(1_800_000_060_000).after(Workout::STALE_AFTER);
        assert_eq!(
            sent(Origin::Replica, Guard::Held, stale_at),
            Err(Refusal::WorkoutFinished(
                WorkoutId::new("workout-1").unwrap()
            ))
        );
    }

    #[test]
    fn a_revised_plan_counts_on_and_leaves_every_pending_proposal_behind() {
        let now = EpochMillis::new(1_800_000_600_000);
        let stored = logged(planned(vec![line("squat", 100.0), line("press", 50.0)]));
        let pending = proposal("proposal-1");
        let settled = proposal("proposal-2");
        let applied = settled.proposal().clone().with_state(ProposalState::Applied);
        let applied = settled.with_proposal(applied);
        let revised = |joined: &Workout| revise_plan(&stored, joined, &[&pending, &applied], now);

        assert_eq!(
            revised(&planned(vec![line("squat", 100.0), line("press", 55.0)])),
            Ok(Changes::new(vec![
                Change::PlanRevised {
                    workout: WorkoutId::new("workout-1").unwrap(),
                    revision: Revision::new(2).unwrap(),
                },
                Change::WorkoutProposalSettled(Settlement::new(
                    WorkoutProposalId::new("proposal-1").unwrap(),
                    ProposalState::Superseded { by: None },
                    now
                )),
            ]))
        );
        assert_eq!(revised(stored.workout()), Ok(Changes::default()));

        let refusal =
            revised(&planned(vec![line("squat", 105.0), line("press", 50.0)])).unwrap_err();
        assert_eq!(refusal.code(), "plan-logged");
        assert_eq!(
            refusal.to_string(),
            "movement squat has a logged set, so its lines stand"
        );
    }
}
