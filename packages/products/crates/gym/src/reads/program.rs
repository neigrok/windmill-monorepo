use std::cmp::Reverse;

use crate::ids::RoutineId;
use crate::proposal::RoutineProposal;
use crate::routine::Routine;
use crate::time::EpochMillis;
use crate::workout::Workout;

// A day of the program, with when it was last trained and the newest change that waits for the person.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramDay {
    routine: Routine,
    last_trained_at: Option<EpochMillis>,
    pending: Option<RoutineProposal>,
}

impl ProgramDay {
    // The day trained most recently first, and those never trained last, each by its place in the program.
    pub fn all(
        routines: Vec<Routine>,
        workouts: &[Workout],
        proposals: &[RoutineProposal],
    ) -> Vec<ProgramDay> {
        let mut days: Vec<ProgramDay> = routines
            .into_iter()
            .map(|routine| ProgramDay::new(routine, workouts, proposals))
            .collect();

        days.sort_by(|left, right| {
            let left_key = (Reverse(left.last_trained_at), left.routine.position());
            let right_key = (Reverse(right.last_trained_at), right.routine.position());
            left_key.cmp(&right_key).then_with(|| left.id().cmp(right.id()))
        });
        days
    }

    pub fn new(
        routine: Routine,
        workouts: &[Workout],
        proposals: &[RoutineProposal],
    ) -> ProgramDay {
        let last_trained_at = workouts
            .iter()
            .filter(|workout| workout.routine() == Some(routine.id()))
            .map(Workout::started_at)
            .max();
        let pending = proposals
            .iter()
            .filter(|proposed| proposed.routine() == routine.id())
            .filter(|proposed| proposed.proposal().is_pending())
            .max_by_key(|proposed| (proposed.proposal().created_at(), proposed.id()));

        ProgramDay {
            last_trained_at,
            pending: pending.cloned(),
            routine,
        }
    }

    pub fn id(&self) -> &RoutineId {
        self.routine.id()
    }

    pub fn routine(&self) -> &Routine {
        &self.routine
    }

    pub fn last_trained_at(&self) -> Option<EpochMillis> {
        self.last_trained_at
    }

    pub fn pending(&self) -> Option<&RoutineProposal> {
        self.pending.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{RoutineProposalId, WorkoutId};
    use crate::plan::PlanEntry;
    use crate::proposal::{Diff, Door, Proposal, ProposalSource, RoutineIntent};
    use crate::values::Name;

    fn id(text: &str) -> RoutineId {
        RoutineId::new(text).unwrap()
    }

    fn day(text: &str, position: u32) -> Routine {
        Routine::new(id(text), Name::new(text), Vec::<PlanEntry>::new()).with_position(position)
    }

    fn trained(workout: &str, routine: &str, at: u64) -> Workout {
        let workout = WorkoutId::new(workout).unwrap();
        Workout::new(workout, EpochMillis::new(at))
            .with_routine(Some(id(routine)), Some(id(routine)))
    }

    fn proposed(proposal: &str, routine: &str, at: u64) -> RoutineProposal {
        let source = ProposalSource::new(Door::Mcp, None, None, None);
        let proposal = Proposal::new(
            RoutineProposalId::new(proposal).unwrap(),
            Diff::new(&[], &[]),
            source,
        );
        RoutineProposal::new(
            id(routine),
            RoutineIntent::Revise,
            Name::new("Push"),
            proposal.with_created_at(EpochMillis::new(at)),
        )
    }

    #[test]
    fn the_program_lists_the_days_as_they_were_trained_each_with_its_newest_waiting_change() {
        let routines = vec![
            day("legs-day", 1),
            day("pull-day", 2),
            day("push-day", 0),
            day("arms-day", 1),
        ];
        let workouts = [
            trained("workout-1", "push-day", 1_000),
            trained("workout-2", "pull-day", 3_000),
            trained("workout-3", "push-day", 2_000),
        ];
        let proposals = [
            proposed("proposal-1", "push-day", 2_000),
            proposed("proposal-2", "push-day", 1_000),
        ];

        let days = ProgramDay::all(routines, &workouts, &proposals);
        let read: Vec<(&str, Option<u64>, Option<&str>)> = days
            .iter()
            .map(|day| {
                (
                    day.id().as_str(),
                    day.last_trained_at().map(EpochMillis::millis),
                    day.pending().map(|proposed| proposed.id().as_str()),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("pull-day", Some(3_000), None),
                ("push-day", Some(2_000), Some("proposal-1")),
                ("arms-day", None, None),
                ("legs-day", None, None),
            ]
        );
    }
}
