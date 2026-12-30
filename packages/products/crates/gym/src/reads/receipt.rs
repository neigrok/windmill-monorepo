use std::collections::BTreeSet;

use crate::coach::{CallRead, Tally, WeekInstant};
use crate::ids::{SetId, WorkoutId};
use crate::time::Week;
use crate::workout::{LoggedSet, NotedSet, NotedWorkout, Workout};

// What a reply handed over, each row once however many reads named it, and the weeks the rows fall in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadReceipt {
    sets: BTreeSet<SetId>,
    workouts: BTreeSet<WorkoutId>,
    weeks: BTreeSet<Week>,
}

impl ReadReceipt {
    pub fn saw_set(&mut self, set: &LoggedSet) {
        self.sets.insert(set.id().clone());
        self.weeks.insert(Week::holding(set.completed_at()));
    }

    pub fn saw_workout(&mut self, workout: &Workout) {
        self.workouts.insert(workout.id().clone());
        self.weeks.insert(Week::holding(workout.started_at()));
    }

    // A workout whole, with every set it holds.
    pub fn saw_whole(&mut self, whole: &NotedWorkout) {
        self.saw_workout(whole.workout());
        for set in whole.sets().iter().map(NotedSet::set) {
            self.saw_set(set);
        }
    }

    // A week the statistics name counts even where nothing was trained in it.
    pub fn saw_week(&mut self, week: Week) {
        self.weeks.insert(week);
    }

    pub fn merge(&mut self, other: ReadReceipt) {
        self.sets.extend(other.sets);
        self.workouts.extend(other.workouts);
        self.weeks.extend(other.weeks);
    }

    pub fn sets(&self) -> &BTreeSet<SetId> {
        &self.sets
    }

    pub fn workouts(&self) -> &BTreeSet<WorkoutId> {
        &self.workouts
    }

    pub fn weeks(&self) -> &BTreeSet<Week> {
        &self.weeks
    }

    pub fn tally(&self) -> Tally {
        Tally::new(
            self.sets.len() as u32,
            self.workouts.len() as u32,
            self.weeks.len() as u32,
        )
    }

    // The rows themselves, as the call that read them keeps them.
    pub fn served(&self) -> CallRead {
        let weeks = self.weeks.iter();
        let weeks = weeks.filter_map(|week| WeekInstant::new(week.start().millis()).ok());

        CallRead::Served {
            workouts: self.workouts.iter().cloned().collect(),
            sets: self.sets.iter().cloned().collect(),
            weeks: weeks.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::time::EpochMillis;
    use crate::values::{HeldLoad, Reps};

    #[test]
    fn a_receipt_counts_each_row_once_and_every_week_a_read_named() {
        let monday = EpochMillis::new(1_800_230_400_000);
        let next_monday = EpochMillis::new(1_800_835_200_000);
        let workout = Workout::new(WorkoutId::new("workout-1").unwrap(), monday);
        let set = LoggedSet::new(
            SetId::new("set-first").unwrap(),
            workout.id().clone(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            monday,
        );

        let mut receipt = ReadReceipt::default();
        receipt.saw_workout(&workout);
        receipt.saw_set(&set);

        let mut other = ReadReceipt::default();
        other.saw_set(&set);
        other.saw_week(Week::holding(next_monday));
        receipt.merge(other);

        assert_eq!(receipt.tally(), Tally::new(1, 1, 2));
        assert_eq!(ReadReceipt::default().tally(), Tally::new(0, 0, 0));
    }
}
