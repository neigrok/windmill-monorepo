use crate::plan::Plan;
use crate::proposal::Diff;
use crate::routine::Routine;
use crate::values::Revision;
use crate::workout::Workout;

// Whether what a workout changed in its plan can go into its routine: only while the routine stands as the workout started from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanOffer {
    Save,
    RoutineChanged,
    Nothing,
}

// What a workout changed in the plan it started with.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanChanges {
    base: Plan,
    diff: Diff,
    offer: PlanOffer,
}

impl PlanChanges {
    // `started` is the plan it started with, where the device that changed it kept that, and `started_from` the revision its routine had then. A device that kept none reads the routine for it, and only once the log has stamped a revision of the plan: a routine that moved under a plan nobody changed says nothing.
    pub fn new(
        workout: &Workout,
        started: Option<&Plan>,
        routine: Option<&Routine>,
        started_from: Option<Revision>,
    ) -> Option<PlanChanges> {
        let plan = workout.plan()?;
        let kept = started.filter(|started| started.routine_name() == plan.routine_name());
        let proven = routine.filter(|_| workout.plan_revision() != Revision::FIRST);
        let base = kept.map(Plan::entries).or(proven.map(Routine::entries))?;
        if base == plan.entries() {
            return None;
        }

        Some(PlanChanges {
            base: plan.with_entries(base.to_vec()),
            diff: Diff::new(base, plan.entries()),
            offer: PlanChanges::offered(plan, kept, routine, started_from),
        })
    }

    fn offered(
        plan: &Plan,
        kept: Option<&Plan>,
        routine: Option<&Routine>,
        started_from: Option<Revision>,
    ) -> PlanOffer {
        let Some(routine) = routine.filter(|routine| routine.entries() != plan.entries()) else {
            return PlanOffer::Nothing;
        };

        let reads_as_started = kept.map(|started| started.entries() == routine.entries());
        let stands = match (routine.revision(), started_from, reads_as_started) {
            (Some(now), Some(then), reads) => now == then && reads.unwrap_or(true),
            // No log has stamped either, so the plan the device kept is all there is to go by.
            (None, None, Some(reads)) => reads,
            (None, None, None) | (Some(_), None, _) | (None, Some(_), _) => {
                return PlanOffer::Nothing;
            }
        };

        match stands {
            true => PlanOffer::Save,
            false => PlanOffer::RoutineChanged,
        }
    }

    // The plan it started with.
    pub fn base(&self) -> &Plan {
        &self.base
    }

    pub fn diff(&self) -> &Diff {
        &self.diff
    }

    pub fn change_count(&self) -> u32 {
        self.diff.change_count(self.base.entries())
    }

    pub fn offer(&self) -> PlanOffer {
        self.offer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, RoutineId, WorkoutId};
    use crate::plan::{PlanEntry, Targets};
    use crate::time::EpochMillis;
    use crate::values::Name;

    fn lines(movements: &[&str]) -> Vec<PlanEntry> {
        let movements = movements.iter().map(|movement| MovementId::new(movement).unwrap());
        movements.map(|movement| PlanEntry::new(movement, Targets::default())).collect()
    }

    // What came with a workout that added a movement, on the device that kept the plan it started with and was never stamped by a log.
    fn offered(routine: Option<&[&str]>) -> (u32, PlanOffer) {
        let started = Plan::new("Big day".to_owned(), lines(&["big-press"]));
        let plan = started.with_entries(lines(&["big-press", "small-press"]));
        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_000),
        );
        let workout = workout.with_plan(plan);
        let routine = routine.map(|movements| {
            let id = RoutineId::new("routine-1").unwrap();
            Routine::new(id, Name::new("Big day"), lines(movements))
        });

        let changes = PlanChanges::new(&workout, Some(&started), routine.as_ref(), None).unwrap();
        (changes.change_count(), changes.offer())
    }

    #[test]
    fn a_plan_no_log_has_stamped_is_offered_by_the_plan_the_device_kept() {
        assert_eq!(offered(Some(&["big-press"])), (1, PlanOffer::Save));
        assert_eq!(
            offered(Some(&["other-press"])),
            (1, PlanOffer::RoutineChanged)
        );
        assert_eq!(
            offered(Some(&["big-press", "small-press"])),
            (1, PlanOffer::Nothing)
        );
        assert_eq!(offered(None), (1, PlanOffer::Nothing));
    }
}
