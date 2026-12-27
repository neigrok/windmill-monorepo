use std::cmp::Ordering;
use std::time::Duration;

use crate::ids::MovementId;
use crate::plan::{PlanEntry, SetTarget};
use crate::reads::progress::{Mark, PerformedSet, Progress, WorkoutProgress};
use crate::reads::standing::{Bests, Standing};
use crate::values::{HeldLoad, Kg, Reps};
use crate::workout::{LoggedSet, LoggedWorkout, Workout};

// What a record beat: the best estimate, the heaviest load, or the most reps at one load. The first outranks the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RecordKind {
    Estimate,
    Heaviest,
    RepsAtLoad,
}

impl RecordKind {
    pub fn name(self) -> &'static str {
        match self {
            RecordKind::Estimate => "e1rm",
            RecordKind::Heaviest => "heaviest",
            RecordKind::RepsAtLoad => "reps-at-weight",
        }
    }
}

// A mark a workout passed, with the one that stood before it.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonalRecord {
    kind: RecordKind,
    movement: MovementId,
    mark: Mark,
    previous: Mark,
}

impl PersonalRecord {
    // At most one a workout, of equal ones the first movement's. A slight workout or an open one earns none.
    pub fn earned(workout: &LoggedWorkout, standing: &Standing) -> Option<PersonalRecord> {
        if workout.workout().is_open() || workout.is_slight() {
            return None;
        }

        let progress = WorkoutProgress::new(workout);
        progress
            .movements()
            .iter()
            .flat_map(|fact| {
                let own = Bests::new(progress.started_at(), fact);
                PersonalRecord::all(fact.movement(), &own, standing.bests(fact.movement()))
            })
            .reduce(|best, record| match record.outranks(&best) {
                true => record,
                false => best,
            })
    }

    // Each needs a mark to have been passed, so a movement's first workout claims nothing.
    fn all(movement: &MovementId, own: &Bests, standing: Option<&Bests>) -> Vec<PersonalRecord> {
        let Some(standing) = standing else {
            return vec![];
        };
        let record = |kind: RecordKind, mark: Mark, previous: Mark| PersonalRecord {
            kind,
            movement: movement.clone(),
            mark,
            previous,
        };
        let mut records = Vec::new();

        if let (Some(mark), Some(previous)) = (own.estimate(), standing.estimate())
            && mark.stated_kg() > previous.stated_kg()
        {
            records.push(record(RecordKind::Estimate, mark, previous));
        }

        if own.heaviest().load() > standing.heaviest().load() {
            records.push(record(
                RecordKind::Heaviest,
                own.heaviest(),
                standing.heaviest(),
            ));
        }

        for mark in own.most_reps() {
            if let Some(previous) = standing.most_reps_at(mark.load())
                && mark.reps() > previous.reps()
            {
                records.push(record(RecordKind::RepsAtLoad, *mark, previous));
            }
        }

        records
    }

    fn outranks(&self, other: &PersonalRecord) -> bool {
        let ranked = other
            .kind
            .cmp(&self.kind)
            .then_with(|| self.mark.score().compare(&other.mark.score()))
            .then_with(|| self.mark.load().kg().total_cmp(&other.mark.load().kg()));

        ranked.is_gt()
    }

    pub fn kind(&self) -> RecordKind {
        self.kind
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn mark(&self) -> Mark {
        self.mark
    }

    pub fn previous(&self) -> Mark {
        self.previous
    }
}

// A workout's heaviest set of a movement, and how many sets it did at that load.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopSet {
    load: HeldLoad,
    reps: Reps,
    count: usize,
}

impl TopSet {
    pub fn new(sets: &[&LoggedSet]) -> Option<TopSet> {
        let performed: Vec<PerformedSet> = sets.iter().map(|set| PerformedSet::new(set)).collect();
        let top = PerformedSet::heaviest(&performed)?;

        Some(TopSet {
            load: top.load(),
            reps: top.reps(),
            count: performed.iter().filter(|set| set.load() == top.load()).count(),
        })
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComparedMovement {
    movement: MovementId,
    now: TopSet,
    before: Option<TopSet>,
    planned: Option<PlanEntry>,
}

impl ComparedMovement {
    pub fn new(
        movement: MovementId,
        now: TopSet,
        before: Option<TopSet>,
        planned: Option<PlanEntry>,
    ) -> ComparedMovement {
        ComparedMovement {
            movement,
            now,
            before,
            planned,
        }
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn now(&self) -> TopSet {
        self.now
    }

    pub fn before(&self) -> Option<TopSet> {
        self.before
    }

    pub fn planned(&self) -> Option<&PlanEntry> {
        self.planned.as_ref()
    }

    // Whether its heaviest set did fewer reps than the plan's heaviest asked, at no more than that load.
    pub fn fell_short(&self) -> bool {
        let targets = self.planned.as_ref().and_then(|line| line.targets().sets());
        let targets = targets.unwrap_or_default();
        let load = |target: &SetTarget| target.load().map(HeldLoad::kg);
        let heaviest = targets.iter().filter(|target| target.load().is_some());
        let heaviest = heaviest.rev().max_by(|left, right| {
            load(left).unwrap_or_default().total_cmp(&load(right).unwrap_or_default())
        });

        let Some(asked) = heaviest.or(targets.first()) else {
            return false;
        };
        let is_fewer = asked.reps().is_some_and(|reps| self.now.reps < reps.logged());
        is_fewer && load(asked).is_none_or(|load| self.now.load.kg() <= load)
    }
}

// A workout beside the last one of the same routine.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    previous: Workout,
    movements: Vec<ComparedMovement>,
}

impl Comparison {
    // A plan may name a movement twice, and its first line is the main work.
    pub fn new(workout: &LoggedWorkout, previous: &LoggedWorkout) -> Comparison {
        let movements = workout
            .movements()
            .into_iter()
            .filter_map(|movement| {
                let now = TopSet::new(&workout.movement_sets(movement))?;
                let before = TopSet::new(&previous.movement_sets(movement));
                let planned = workout.workout().planned();
                let line = planned.iter().find(|entry| entry.movement() == movement).cloned();
                Some(ComparedMovement::new(movement.clone(), now, before, line))
            })
            .collect();

        Comparison {
            previous: previous.workout().clone(),
            movements,
        }
    }

    pub fn previous(&self) -> &Workout {
        &self.previous
    }

    // In the order this workout first did them.
    pub fn movements(&self) -> &[ComparedMovement] {
        &self.movements
    }
}

// How a workout went: its totals, and where it is not slight the record it earned and the last time beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    length: Duration,
    set_count: usize,
    top_estimate_kg: Option<Kg>,
    is_slight: bool,
    record: Option<PersonalRecord>,
    comparison: Option<Comparison>,
}

impl Review {
    // Of the other workouts given, it stands against the finished ones that began before it.
    pub fn new(workout: &LoggedWorkout, others: &[LoggedWorkout]) -> Review {
        let own = workout.workout();
        let ended_at = own.finish().map_or(workout.last_activity(), |finish| finish.at());
        let totals = Review {
            length: ended_at.since(own.started_at()),
            set_count: workout.sets().len(),
            top_estimate_kg: WorkoutProgress::new(workout).top_estimate_kg().map(Kg::new),
            is_slight: workout.is_slight(),
            record: None,
            comparison: None,
        };
        if totals.is_slight {
            return totals;
        }

        let earlier: Vec<&LoggedWorkout> = others
            .iter()
            .filter(|other| !other.workout().is_open())
            .filter(|other| other.workout().compare_start(own) == Ordering::Less)
            .collect();
        let previous = earlier
            .iter()
            .filter(|other| own.routine().is_some() && other.workout().routine() == own.routine())
            .max_by(|left, right| left.workout().compare_start(right.workout()));

        Review {
            record: PersonalRecord::earned(workout, &Standing::new(&Progress::new(&earlier))),
            comparison: previous.map(|previous| Comparison::new(workout, previous)),
            ..totals
        }
    }

    // To its finish, or while it is open to its last set. Nothing where a device dated the end before the start.
    pub fn length(&self) -> Duration {
        self.length
    }

    pub fn set_count(&self) -> usize {
        self.set_count
    }

    pub fn top_estimate_kg(&self) -> Option<f64> {
        self.top_estimate_kg.map(Kg::get)
    }

    pub fn is_slight(&self) -> bool {
        self.is_slight
    }

    pub fn record(&self) -> Option<&PersonalRecord> {
        self.record.as_ref()
    }

    pub fn comparison(&self) -> Option<&Comparison> {
        self.comparison.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{RoutineId, SetId, WorkoutId};
    use crate::plan::{Plan, Targets};
    use crate::time::EpochMillis;
    use crate::values::TargetReps;
    use crate::workout::{ClosedBy, Finish};

    fn day(count: u64) -> EpochMillis {
        EpochMillis::new(1_800_000_000_000 + count * 86_400_000)
    }

    fn set(id: &str, movement: &str, kg: f64, reps: i64) -> LoggedSet {
        LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-5").unwrap(),
            MovementId::new(movement).unwrap(),
            HeldLoad::new(kg).unwrap(),
            Reps::new(reps).unwrap(),
            day(5),
        )
    }

    // A finished workout of four sets of one movement.
    fn squats(id: &str, at: EpochMillis, kg: f64) -> LoggedWorkout {
        let id = WorkoutId::new(id).unwrap();
        let sets = (0..4)
            .map(|place| {
                LoggedSet::new(
                    SetId::new(&format!("{}-set-{place}", id.as_str())).unwrap(),
                    id.clone(),
                    MovementId::new("squat").unwrap(),
                    HeldLoad::new(kg).unwrap(),
                    Reps::new(5).unwrap(),
                    at,
                )
            })
            .collect();

        let finish = Finish::new(at, Some(ClosedBy::Finish));
        LoggedWorkout::new(Workout::new(id, at).with_finish(finish), sets)
    }

    #[test]
    fn a_workout_stands_beside_the_last_finished_one_of_its_routine_before_it() {
        let routine = Some(RoutineId::new("routine-1").unwrap());
        let of_routine = |workout: LoggedWorkout| {
            let own = workout.workout().clone().with_routine(routine.clone(), routine.clone());
            LoggedWorkout::new(own, workout.sets().to_vec())
        };
        let own = Workout::new(WorkoutId::new("workout-5").unwrap(), day(5))
            .with_routine(routine.clone(), routine.clone());
        let line = |reps: i64| {
            let target = SetTarget::new(Some(TargetReps::new(reps).unwrap()), None);
            let targets = Targets::new(Some(vec![target]), None);
            PlanEntry::new(MovementId::new("squat").unwrap(), targets)
        };
        let workout = LoggedWorkout::new(
            own.with_plan(Plan::new("Leg day".to_owned(), vec![line(5), line(8)])),
            vec![
                set("set-0001", "squat", 100.0, 5),
                set("set-0002", "squat", 110.0, 3),
                set("set-0003", "squat", 110.0, 2),
                set("set-0004", "press", 50.0, 5),
            ],
        );

        let open = Workout::new(WorkoutId::new("workout-4").unwrap(), day(4))
            .with_routine(routine.clone(), routine.clone());
        let unlinked = squats("workout-3", day(3), 130.0);
        let unlinked = LoggedWorkout::new(
            unlinked.workout().clone().with_routine(None, routine.clone()),
            unlinked.sets().to_vec(),
        );
        let others = [
            of_routine(squats("workout-2", day(2), 105.0)),
            of_routine(squats("workout-1", day(1), 95.0)),
            unlinked,
            LoggedWorkout::new(open, vec![]),
            of_routine(squats("workout-6", day(6), 140.0)),
        ];

        let review = Review::new(&workout, &others);
        let comparison = review.comparison().unwrap();
        assert_eq!(comparison.previous().id().as_str(), "workout-2");

        let top = |top: TopSet| {
            format!(
                "{}x{} in {} sets",
                top.load().kg(),
                top.reps().count(),
                top.count()
            )
        };
        let compared: Vec<(&str, String, Option<String>)> = comparison
            .movements()
            .iter()
            .map(|row| {
                (
                    row.movement().as_str(),
                    top(row.now()),
                    row.before().map(top),
                )
            })
            .collect();
        assert_eq!(
            compared,
            [
                (
                    "squat",
                    "110x3 in 2 sets".to_owned(),
                    Some("105x5 in 4 sets".to_owned())
                ),
                ("press", "50x5 in 1 sets".to_owned(), None),
            ]
        );
        assert_eq!(comparison.movements()[0].planned(), Some(&line(5)));

        let record = review.record().map(|record| (record.kind(), record.previous().load().kg()));
        assert_eq!(record, None);
    }

    #[test]
    fn a_workout_claims_the_record_that_ranks_first() {
        let claimed = |sets: [LoggedSet; 4], earlier: [LoggedSet; 4]| {
            let id = WorkoutId::new("workout-5").unwrap();
            let finished = |at: EpochMillis, sets: Vec<LoggedSet>| {
                let finish = Finish::new(at, Some(ClosedBy::Finish));
                LoggedWorkout::new(Workout::new(id.clone(), at).with_finish(finish), sets)
            };
            let earlier = finished(day(1), earlier.to_vec());
            let standing = Standing::new(&Progress::new(&[&earlier]));

            let workout = finished(day(5), sets.to_vec());
            let record = PersonalRecord::earned(&workout, &standing).unwrap();
            let mark = record.mark();
            format!(
                "{} {} {}x{} over {}x{}",
                record.kind().name(),
                record.movement().as_str(),
                mark.load().kg(),
                mark.reps().count(),
                record.previous().load().kg(),
                record.previous().reps().count(),
            )
        };
        let sets = |a: LoggedSet, b: LoggedSet| {
            [
                a,
                b,
                set("set-0003", "row", 40.0, 5),
                set("set-0004", "row", 40.0, 5),
            ]
        };
        let one = |kg: f64, reps: i64| set("set-0002", "press", kg, reps);
        let other = |kg: f64, reps: i64| set("set-0001", "squat", kg, reps);

        assert_eq!(
            claimed(
                sets(one(200.0, 12), other(60.0, 5)),
                sets(one(150.0, 12), other(50.0, 5))
            ),
            "e1rm squat 60x5 over 50x5"
        );
        assert_eq!(
            claimed(
                sets(one(200.0, 12), other(60.0, 15)),
                sets(one(200.0, 11), other(50.0, 15))
            ),
            "heaviest squat 60x15 over 50x15"
        );
        assert_eq!(
            claimed(
                sets(one(60.0, 5), other(100.0, 5)),
                sets(one(50.0, 5), other(90.0, 5))
            ),
            "e1rm squat 100x5 over 90x5"
        );
        assert_eq!(
            claimed(
                sets(one(110.0, 3), other(100.0, 10)),
                sets(one(100.0, 3), other(90.0, 10))
            ),
            "e1rm squat 100x10 over 90x10"
        );
        assert_eq!(
            claimed(
                sets(one(74.25, 4), other(76.5, 3)),
                sets(one(50.0, 5), other(50.0, 5))
            ),
            "e1rm squat 76.5x3 over 50x5"
        );
        assert_eq!(
            claimed(
                sets(one(100.0, 5), other(100.0, 5)),
                sets(one(90.0, 5), other(90.0, 5))
            ),
            "e1rm press 100x5 over 90x5"
        );
    }

    #[test]
    fn a_movement_falls_short_only_of_the_plan_s_heaviest_set() {
        let target = |reps: i64, kg: Option<f64>| {
            let load = kg.map(|kg| HeldLoad::new(kg).unwrap());
            SetTarget::new(Some(TargetReps::new(reps).unwrap()), load)
        };
        let fell_short = |kg: f64, reps: i64, targets: &[SetTarget]| {
            let movement = MovementId::new("squat").unwrap();
            let now = TopSet::new(&[&set("set-0001", "squat", kg, reps)]).unwrap();
            let targets = Targets::new(Some(targets.to_vec()), None);
            let planned = PlanEntry::new(movement.clone(), targets);
            ComparedMovement::new(movement, now, None, Some(planned)).fell_short()
        };

        let ramp = [target(8, Some(60.0)), target(5, Some(100.0))];
        assert!(fell_short(100.0, 4, &ramp));
        assert!(fell_short(90.0, 4, &ramp));
        assert!(!fell_short(100.0, 5, &ramp));
        assert!(!fell_short(110.0, 3, &ramp));

        let unloaded = [target(8, None)];
        assert!(fell_short(110.0, 7, &unloaded));
        assert!(!fell_short(110.0, 7, &[]));
    }
}
