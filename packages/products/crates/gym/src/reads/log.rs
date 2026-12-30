use std::collections::BTreeSet;

use crate::ids::WorkoutId;
use crate::movement::Movements;
use crate::reads::history::PageCursor;
use crate::reads::progress::{Progress, WorkoutProgress};
use crate::reads::review::PersonalRecord;
use crate::reads::standing::Standing;
use crate::reads::volume::SetVolume;
use crate::values::{Kg, Name};
use crate::workout::{LoggedWorkout, Workout};

// A workout as the log lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct LogRow {
    workout: Workout,
    set_count: usize,
    tonnage_kg: Option<Kg>,
    movement_names: BTreeSet<Name>,
    progress: WorkoutProgress,
    closed_itself: bool,
    earned_record: bool,
}

impl LogRow {
    pub fn new(workout: &LoggedWorkout, movements: &Movements, earned_record: bool) -> LogRow {
        LogRow {
            workout: workout.workout().clone(),
            set_count: workout.sets().len(),
            tonnage_kg: SetVolume::total_kg(SetVolume::all(workout.sets(), movements)).map(Kg::new),
            movement_names: workout
                .movements()
                .into_iter()
                .filter_map(|movement| movements.find(movement))
                .map(|movement| movement.name().clone())
                .collect(),
            progress: WorkoutProgress::new(workout),
            closed_itself: workout.closed_itself(),
            earned_record,
        }
    }

    // A page's rows, in its order. `earlier` are the workouts that began before the page's oldest.
    pub fn page(
        page: &[LoggedWorkout],
        earlier: &[LoggedWorkout],
        movements: &Movements,
    ) -> Vec<LogRow> {
        let mut oldest_first: Vec<&LoggedWorkout> = page.iter().collect();
        order::sort_by(&mut oldest_first, |left, right| {
            left.workout().compare_start(right.workout())
        });

        let earlier: Vec<&LoggedWorkout> = earlier.iter().collect();
        let mut standing = Standing::new(&Progress::new(&earlier));
        let mut recorded: BTreeSet<&WorkoutId> = BTreeSet::new();
        for workout in oldest_first {
            if workout.workout().is_open() {
                continue;
            }
            if PersonalRecord::earned(workout, &standing).is_some() {
                recorded.insert(workout.id());
            }
            standing.add(&WorkoutProgress::new(workout));
        }

        page.iter()
            .map(|workout| LogRow::new(workout, movements, recorded.contains(workout.id())))
            .collect()
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn set_count(&self) -> usize {
        self.set_count
    }

    // Absent where a set's movement is unknown, so the sum would be short.
    pub fn tonnage_kg(&self) -> Option<f64> {
        self.tonnage_kg.map(Kg::get)
    }

    pub fn movement_names(&self) -> &BTreeSet<Name> {
        &self.movement_names
    }

    pub fn progress(&self) -> &WorkoutProgress {
        &self.progress
    }

    pub fn closed_itself(&self) -> bool {
        self.closed_itself
    }

    pub fn earned_record(&self) -> bool {
        self.earned_record
    }
}

// A page of the log, newest first, and where the next one begins.
#[derive(Clone, Debug, PartialEq)]
pub struct LogPage {
    rows: Vec<LogRow>,
    next: Option<PageCursor>,
}

impl LogPage {
    // `found` is the page and one workout past it where there is one, `log` every workout there is.
    pub fn new(
        found: &[LoggedWorkout],
        count: usize,
        log: Vec<LoggedWorkout>,
        movements: &Movements,
    ) -> LogPage {
        let page = &found[..count.min(found.len())];
        let Some(oldest) = page.last() else {
            return LogPage {
                rows: Vec::new(),
                next: None,
            };
        };

        let earlier: Vec<LoggedWorkout> = log
            .into_iter()
            .filter(|workout| workout.workout().compare_start(oldest.workout()).is_lt())
            .collect();
        LogPage {
            rows: LogRow::page(page, &earlier, movements),
            next: (found.len() > count).then(|| PageCursor::following(oldest.workout())),
        }
    }

    pub fn rows(&self) -> &[LogRow] {
        &self.rows
    }

    pub fn next(&self) -> Option<&PageCursor> {
        self.next.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, SetId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::time::EpochMillis;
    use crate::values::{HeldLoad, Name, Reps};
    use crate::workout::{ClosedBy, Finish, LoggedSet};

    // A finished workout of squats, each set of five a second after the last.
    fn squats(id: &str, started_at: EpochMillis, loads: &[f64]) -> LoggedWorkout {
        let id = WorkoutId::new(id).unwrap();
        let sets = loads
            .iter()
            .enumerate()
            .map(|(place, kg)| {
                LoggedSet::new(
                    SetId::new(&format!("{}-set-{place}", id.as_str())).unwrap(),
                    id.clone(),
                    MovementId::new("squat").unwrap(),
                    HeldLoad::new(*kg).unwrap(),
                    Reps::new(5).unwrap(),
                    EpochMillis::new(started_at.millis() + 1_000 * place as u64),
                )
            })
            .collect();

        let workout = Workout::new(id, started_at)
            .with_finish(Finish::new(started_at, Some(ClosedBy::Finish)));
        LoggedWorkout::new(workout, sets)
    }

    #[test]
    fn a_page_marks_the_workouts_that_beat_every_one_before_them() {
        let seeds = Seeds::new(vec![SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let day = |count: u64| EpochMillis::new(1_800_000_000_000 + count * 86_400_000);

        let earlier = [squats("workout-1", day(0), &[107.5; 4])];
        let page = [
            squats("workout-6", day(5), &[115.0; 4]),
            squats("workout-5", day(4), &[120.0; 3]),
            squats("workout-4", day(3), &[110.0; 4]),
            squats("workout-3", day(2), &[105.0; 4]),
            squats("workout-2", day(1), &[100.0; 4]),
        ];

        let rows = LogRow::page(&page, &earlier, &movements);
        let read: Vec<(&str, usize, Option<f64>, bool)> = rows
            .iter()
            .map(|row| {
                (
                    row.workout().id().as_str(),
                    row.set_count(),
                    row.tonnage_kg(),
                    row.earned_record(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("workout-6", 4, Some(2_300.0), false),
                ("workout-5", 3, Some(1_800.0), false),
                ("workout-4", 4, Some(2_200.0), true),
                ("workout-3", 4, Some(2_100.0), false),
                ("workout-2", 4, Some(2_000.0), false),
            ]
        );
        assert_eq!(
            rows[0].movement_names(),
            &BTreeSet::from([Name::new("Squat")])
        );

        let [_, fifth, fourth, third, _] = page;
        let trained = vec![
            earlier[0].clone(),
            fifth.clone(),
            fourth.clone(),
            third.clone(),
        ];
        let last = LogPage::new(
            &[fifth.clone(), fourth.clone()],
            2,
            trained.clone(),
            &movements,
        );
        let first = LogPage::new(&[fifth, fourth.clone(), third], 2, trained, &movements);
        assert_eq!(first.rows(), &rows[1..3]);
        assert_eq!(last.rows(), first.rows());
        assert_eq!(
            [first.next(), last.next()],
            [Some(&PageCursor::following(fourth.workout())), None]
        );
    }
}
