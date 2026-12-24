use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::ids::WorkoutProposalId;
use crate::intent::Named;
use crate::movement::Movements;
use crate::proposal::{Outdated, Verdict, WorkoutProposal};
use crate::rules::entered_lines::EnteredLines;
use crate::time::EpochMillis;
use crate::workout::LoggedWorkout;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyWorkoutProposal {
    id: WorkoutProposalId,
}

impl ApplyWorkoutProposal {
    pub fn new(id: WorkoutProposalId) -> ApplyWorkoutProposal {
        ApplyWorkoutProposal { id }
    }

    // `workout` is the one the proposal is over. Its loads are judged here, as a plan write is held to no floor.
    pub fn run(
        self,
        held: &Named<WorkoutProposal>,
        workout: Option<&LoggedWorkout>,
        movements: &Movements,
        now: EpochMillis,
    ) -> Result<Changes, Refusal> {
        let applied = held.standing(RecordRef::WorkoutProposal(self.id))?;
        let outdated = applied.superseded_reason(workout, now);
        let Some(settlement) = applied.proposal().settle(Verdict::Apply, outdated, now)? else {
            return Ok(Changes::default());
        };

        let Some(workout) = workout else {
            return Err(Refusal::ProposalSuperseded(Outdated::WorkoutFinished));
        };
        if let Some(reason) = applied.outdated(workout, now) {
            return Err(Refusal::ProposalSuperseded(reason));
        }
        let Some(plan) = workout.workout().plan() else {
            return Err(Refusal::PlanAbsent(workout.id().clone()));
        };

        let document = applied.proposal().changes().document();
        let lines = EnteredLines::new(plan.entries(), &document, movements);
        lines.refuse_loads_past_bound()?;
        lines.refuse_loads_below_floor()?;

        Ok(Changes::new(vec![
            Change::WorkoutProposalSettled(settlement),
            Change::WorkoutPlanned {
                workout: workout.id().clone(),
                plan: plan.with_entries(document),
            },
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, WorkoutId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::{Plan, PlanEntry, SetTarget, Targets};
    use crate::proposal::{Diff, Door, Proposal, ProposalSource, ProposalState, Settlement};
    use crate::values::{HeldLoad, Name, Revision};
    use crate::workout::{ClosedBy, Finish, Workout};

    fn line(kg: f64) -> PlanEntry {
        let target = SetTarget::new(None, Some(HeldLoad::new(kg).unwrap()));
        let targets = Targets::new(Some(vec![target]), None);
        PlanEntry::new(MovementId::new("squat").unwrap(), targets)
    }

    // A workout begun at 1,800,000,000,000 over a plan of one squat at 100 kg.
    fn workout() -> LoggedWorkout {
        let started_at = EpochMillis::new(1_800_000_000_000);
        let workout = Workout::new(WorkoutId::new("workout-1").unwrap(), started_at)
            .with_plan(Plan::new("Leg day".to_owned(), vec![line(100.0)]));
        LoggedWorkout::new(workout, vec![])
    }

    fn proposal(kg: f64) -> WorkoutProposal {
        WorkoutProposal::new(
            WorkoutId::new("workout-1").unwrap(),
            Proposal::new(
                WorkoutProposalId::new("proposal-1").unwrap(),
                Diff::new(&[line(100.0)], &[line(kg)]),
                ProposalSource::new(Door::Ask, None, None, None),
            )
            .with_base_revision(Revision::FIRST),
        )
    }

    fn applied(
        held: Named<WorkoutProposal>,
        workout: Option<&LoggedWorkout>,
    ) -> Result<Changes, Refusal> {
        let now = EpochMillis::new(1_800_000_600_000);
        let seeds = Seeds::new(vec![SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let id = WorkoutProposalId::new("proposal-1").unwrap();
        ApplyWorkoutProposal::new(id).run(&held, workout, &movements, now)
    }

    #[test]
    fn an_applied_proposal_rewrites_the_plan_under_its_routine_name() {
        assert_eq!(
            applied(Named::Alive(proposal(95.0)), Some(&workout())),
            Ok(Changes::new(vec![
                Change::WorkoutProposalSettled(Settlement::new(
                    WorkoutProposalId::new("proposal-1").unwrap(),
                    ProposalState::Applied,
                    EpochMillis::new(1_800_000_600_000)
                )),
                Change::WorkoutPlanned {
                    workout: WorkoutId::new("workout-1").unwrap(),
                    plan: Plan::new("Leg day".to_owned(), vec![line(95.0)]),
                },
            ]))
        );
    }

    #[test]
    fn a_proposal_is_applied_once_while_its_workout_is_open_over_the_plan_it_was_made_for() {
        let pending = proposal(95.0);
        let in_state = |state: ProposalState<WorkoutProposalId>| {
            let proposal = pending.proposal().clone().with_state(state);
            Named::Alive(pending.clone().with_proposal(proposal))
        };
        let open = workout();
        assert_eq!(
            applied(in_state(ProposalState::Applied), Some(&open)),
            Ok(Changes::default())
        );

        let finish = Finish::new(EpochMillis::new(1_800_000_300_000), Some(ClosedBy::Finish));
        let finished = open.clone().with_finish(finish);
        let revised = LoggedWorkout::new(
            open.workout().clone().with_plan_revision(Revision::new(2).unwrap()),
            vec![],
        );
        let newer = Some(WorkoutProposalId::new("proposal-2").unwrap());
        let refusals = [
            applied(Named::Unknown, Some(&open)),
            applied(Named::Dead, Some(&open)),
            applied(in_state(ProposalState::Dismissed), Some(&open)),
            applied(
                in_state(ProposalState::Superseded { by: newer }),
                Some(&open),
            ),
            applied(Named::Alive(pending.clone()), None),
            applied(Named::Alive(pending.clone()), Some(&finished)),
            applied(Named::Alive(pending.clone()), Some(&revised)),
            applied(Named::Alive(proposal(2_000.01)), Some(&open)),
            applied(Named::Alive(proposal(-5.0)), Some(&open)),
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
                "proposal-superseded",
                "invalid",
                "invalid"
            ]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "the account holds no workout proposal proposal-1",
                "workout proposal proposal-1 is deleted",
                "the proposal is already dismissed",
                "the proposal is out of date: replaced",
                "the proposal is out of date: workout-finished",
                "the proposal is out of date: workout-finished",
                "the proposal is out of date: workout-changed",
                "a load lies within 2000 kg either way, and this one does not",
                "movement squat is loaded with 0 kg or more, and this load is below it",
            ]
        );
    }
}
