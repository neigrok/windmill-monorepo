use std::cmp::{Ordering, Reverse};
use std::collections::BTreeMap;

use crate::ids::RoutineId;
use crate::proposal::RoutineProposal;
use crate::routine::Routine;
use crate::time::EpochMillis;
use crate::workout::Workout;

// When each routine was last trained, by the trainings it is told of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LastTrainings {
    started_at: BTreeMap<RoutineId, EpochMillis>,
}

impl LastTrainings {
    pub fn new(trainings: &[(&RoutineId, EpochMillis)]) -> LastTrainings {
        let mut started_at: BTreeMap<RoutineId, EpochMillis> = BTreeMap::new();
        for (routine, at) in trainings {
            let latest = started_at.entry((*routine).clone()).or_insert(*at);
            *latest = (*latest).max(*at);
        }

        LastTrainings { started_at }
    }

    pub fn find(&self, routine: &RoutineId) -> Option<EpochMillis> {
        self.started_at.get(routine).copied()
    }

    // The one trained most recently first, and those never trained last, each by its place in the program.
    pub fn compare(&self, left: &Routine, right: &Routine) -> Ordering {
        let left_key = (Reverse(self.find(left.id())), left.position());
        let right_key = (Reverse(self.find(right.id())), right.position());

        left_key.cmp(&right_key).then_with(|| left.id().cmp(right.id()))
    }
}

// A day of the program, with when it was last trained and the newest change that waits for the person.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramDay {
    routine: Routine,
    last_trained_at: Option<EpochMillis>,
    pending: Option<RoutineProposal>,
}

impl ProgramDay {
    // In the order they were trained. A day counts the workouts that were started from it, as every client of the abilities does; one that a person's history alone links to it does not count.
    pub fn all(
        mut routines: Vec<Routine>,
        workouts: &[Workout],
        proposals: &[RoutineProposal],
    ) -> Vec<ProgramDay> {
        let trainings: Vec<(&RoutineId, EpochMillis)> = workouts
            .iter()
            .filter_map(|workout| Some((workout.routine()?, workout.started_at())))
            .collect();
        let last_trainings = LastTrainings::new(&trainings);
        routines.sort_by(|left, right| last_trainings.compare(left, right));

        routines
            .into_iter()
            .map(|routine| ProgramDay::new(routine, &last_trainings, proposals))
            .collect()
    }

    pub fn new(
        routine: Routine,
        last_trainings: &LastTrainings,
        proposals: &[RoutineProposal],
    ) -> ProgramDay {
        let pending = proposals
            .iter()
            .filter(|proposed| proposed.routine() == routine.id())
            .filter(|proposed| proposed.proposal().is_pending())
            .max_by_key(|proposed| (proposed.proposal().created_at(), proposed.id()));

        ProgramDay {
            last_trained_at: last_trainings.find(routine.id()),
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
    fn a_routine_was_last_trained_at_the_newest_of_its_trainings_in_whatever_order_they_come() {
        let push = id("push-day");
        let pull = id("pull-day");
        let at = EpochMillis::new;

        let last_trainings = LastTrainings::new(&[
            (&push, at(2_000)),
            (&push, at(3_000)),
            (&pull, at(4_000)),
            (&push, at(1_000)),
        ]);

        let found = ["push-day", "pull-day", "legs-day"].map(|day| last_trainings.find(&id(day)));
        assert_eq!(found, [Some(at(3_000)), Some(at(4_000)), None]);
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
            // Linked to its day by the history alone.
            Workout::new(
                WorkoutId::new("workout-4").unwrap(),
                EpochMillis::new(4_000),
            )
            .with_routine(None, Some(id("legs-day"))),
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
