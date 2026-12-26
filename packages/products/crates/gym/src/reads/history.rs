use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use crate::errors::QueryError;
use crate::ids::{MovementId, RoutineId, WorkoutId};
use crate::movement::{Equipment, Movement, Movements};
use crate::reads::progress::Progress;
use crate::reads::volume::{LoadsMoved, SetVolume};
use crate::time::{Day, EpochMillis, Month, Period, Zone};
use crate::values::{Kg, Name, Words};
use crate::workout::{LoggedSet, LoggedWorkout, Workout};

// The part of the log a reader asks for: by the instant workouts began, and by what they hold or came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryFilter {
    // None where what was asked for and what may be read have no instant in common.
    period: Option<Period>,
    movement: Option<MovementId>,
    routine: Option<RoutineId>,
}

impl HistoryFilter {
    pub fn new(period: Period) -> HistoryFilter {
        HistoryFilter {
            period: Some(period),
            movement: None,
            routine: None,
        }
    }

    // What of this lies in a period too: a filter only ever narrows what its reader may see.
    pub fn within(self, period: Period) -> HistoryFilter {
        HistoryFilter {
            period: self.period.and_then(|asked| asked.common(period)),
            ..self
        }
    }

    pub fn with_movement(self, movement: MovementId) -> HistoryFilter {
        HistoryFilter {
            movement: Some(movement),
            ..self
        }
    }

    // By the link history keeps, which outlasts the routine.
    pub fn with_routine(self, routine: RoutineId) -> HistoryFilter {
        HistoryFilter {
            routine: Some(routine),
            ..self
        }
    }

    pub fn admits(&self, workout: &LoggedWorkout) -> bool {
        let own = workout.workout();

        !own.is_open()
            && self.period.is_some_and(|period| period.holds(own.started_at()))
            && self.movement.as_ref().is_none_or(|movement| workout.has_logged(movement))
            && self.routine.as_ref().is_none_or(|routine| own.history_routine() == Some(routine))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageLimit(usize);

impl PageLimit {
    pub const RANGE: RangeInclusive<usize> = 1..=200;
    pub const DEFAULT: PageLimit = PageLimit(50);

    pub fn new(limit: usize) -> Result<PageLimit, QueryError> {
        if !PageLimit::RANGE.contains(&limit) {
            return Err(QueryError::Limit {
                limit,
                bounds: PageLimit::RANGE,
            });
        }

        Ok(PageLimit(limit))
    }

    pub fn count(self) -> usize {
        self.0
    }
}

// Where a page resumes: before the workout the last page ended with, or before an instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageCursor {
    at: EpochMillis,
    workout: Option<WorkoutId>,
}

impl PageCursor {
    pub fn new(at: EpochMillis, workout: Option<WorkoutId>) -> Result<PageCursor, QueryError> {
        if at > EpochMillis::MAX {
            return Err(QueryError::InstantPastEnd { at });
        }

        Ok(PageCursor { at, workout })
    }

    // The page after the one this workout ends.
    pub fn following(last: &Workout) -> PageCursor {
        PageCursor {
            at: last.started_at(),
            workout: Some(last.id().clone()),
        }
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }

    pub fn workout(&self) -> Option<&WorkoutId> {
        self.workout.as_ref()
    }

    // In the history's own order, where of workouts that began together the lower id comes first.
    pub fn precedes(&self, workout: &Workout) -> bool {
        match workout.started_at().cmp(&self.at) {
            Ordering::Less => true,
            Ordering::Equal => self.workout.as_ref().is_none_or(|last| last < workout.id()),
            Ordering::Greater => false,
        }
    }
}

// What a movement was when the history was read, which a frozen link keeps showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryMovement {
    id: MovementId,
    name: Name,
    equipment: Equipment,
    moved: LoadsMoved,
}

impl HistoryMovement {
    pub fn new(movement: &Movement) -> HistoryMovement {
        HistoryMovement {
            id: movement.id().clone(),
            name: movement.name().clone(),
            equipment: movement.equipment(),
            moved: LoadsMoved::new(movement),
        }
    }

    // As a link froze it, whatever the movement has become since.
    pub fn frozen(
        id: MovementId,
        name: Name,
        equipment: Equipment,
        moved: LoadsMoved,
    ) -> HistoryMovement {
        HistoryMovement {
            id,
            name,
            equipment,
            moved,
        }
    }

    pub fn id(&self) -> &MovementId {
        &self.id
    }

    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    pub fn equipment(&self) -> Equipment {
        self.equipment
    }

    pub fn moved(&self) -> LoadsMoved {
        self.moved
    }
}

// A finished workout with what its movements were. One that no longer resolves is left out of `movements`.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryWorkout {
    logged: LoggedWorkout,
    movements: BTreeMap<MovementId, HistoryMovement>,
}

impl HistoryWorkout {
    pub fn new(logged: LoggedWorkout, movements: &Movements) -> HistoryWorkout {
        let performed = logged
            .movements()
            .into_iter()
            .filter_map(|movement| movements.find(movement))
            .map(|movement| (movement.id().clone(), HistoryMovement::new(&movement)))
            .collect();

        HistoryWorkout {
            logged,
            movements: performed,
        }
    }

    pub fn frozen(logged: LoggedWorkout, movements: Vec<HistoryMovement>) -> HistoryWorkout {
        HistoryWorkout {
            logged,
            movements: movements
                .into_iter()
                .map(|movement| (movement.id.clone(), movement))
                .collect(),
        }
    }

    pub fn logged(&self) -> &LoggedWorkout {
        &self.logged
    }

    pub fn workout(&self) -> &Workout {
        self.logged.workout()
    }

    pub fn sets(&self) -> &[LoggedSet] {
        self.logged.sets()
    }

    pub fn movement(&self, id: &MovementId) -> Option<&HistoryMovement> {
        self.movements.get(id)
    }

    // In the order of the movements' ids.
    pub fn movements(&self) -> impl Iterator<Item = &HistoryMovement> {
        self.movements.values()
    }

    // Of the whole workout, or of its sets of one movement.
    pub fn totals(&self, movement: Option<&MovementId>) -> HistoryTotals {
        HistoryTotals::new(&[self], movement)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct HistoryTotals {
    workout_count: usize,
    set_count: usize,
    rep_count: u64,
    tonnage_kg: Option<Kg>,
}

impl HistoryTotals {
    pub fn new(workouts: &[&HistoryWorkout], movement: Option<&MovementId>) -> HistoryTotals {
        let mut rep_count = 0;
        let mut volumes = Vec::new();
        for workout in workouts {
            for set in workout.sets() {
                if movement.is_some_and(|movement| set.movement() != movement) {
                    continue;
                }

                let moved = workout.movement(set.movement()).map(HistoryMovement::moved);
                rep_count += u64::from(set.reps().count());
                volumes.push(SetVolume::new(
                    set.id().clone(),
                    set.load(),
                    set.reps(),
                    moved,
                ));
            }
        }

        HistoryTotals {
            workout_count: workouts.len(),
            set_count: volumes.len(),
            rep_count,
            tonnage_kg: SetVolume::total_kg(volumes).map(Kg::new),
        }
    }

    pub fn workout_count(&self) -> usize {
        self.workout_count
    }

    pub fn set_count(&self) -> usize {
        self.set_count
    }

    pub fn rep_count(&self) -> u64 {
        self.rep_count
    }

    // Absent where a set's movement is unknown, so the sum would be short.
    pub fn tonnage_kg(&self) -> Option<f64> {
        self.tonnage_kg.map(Kg::get)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryMonth {
    month: Month,
    workout_count: usize,
}

impl HistoryMonth {
    pub fn new(month: Month, workout_count: usize) -> HistoryMonth {
        HistoryMonth {
            month,
            workout_count,
        }
    }

    pub fn month(&self) -> Month {
        self.month
    }

    pub fn workout_count(&self) -> usize {
        self.workout_count
    }
}

// A movement to narrow the history to, by the name the newest of its workouts knows it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementFacet {
    id: MovementId,
    movement: Option<HistoryMovement>,
    workout_count: usize,
}

impl MovementFacet {
    pub fn new(id: MovementId, movement: Option<HistoryMovement>) -> MovementFacet {
        MovementFacet {
            id,
            movement,
            workout_count: 0,
        }
    }

    pub fn count_workout(&mut self) {
        self.workout_count += 1;
    }

    // Absent where the movement is unknown.
    pub fn name(&self) -> Option<&str> {
        self.movement.as_ref().map(HistoryMovement::name)
    }

    pub fn id(&self) -> &MovementId {
        &self.id
    }

    pub fn movement(&self) -> Option<&HistoryMovement> {
        self.movement.as_ref()
    }

    pub fn workout_count(&self) -> usize {
        self.workout_count
    }
}

// A routine to narrow the history to, by the name its newest workout is shown by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutineFacet {
    id: RoutineId,
    name: Option<Words>,
    workout_count: usize,
}

impl RoutineFacet {
    pub fn new(id: RoutineId, name: Option<String>) -> RoutineFacet {
        RoutineFacet {
            id,
            name: name.map(Words::new),
            workout_count: 0,
        }
    }

    pub fn count_workout(&mut self) {
        self.workout_count += 1;
    }

    pub fn id(&self) -> &RoutineId {
        &self.id
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_ref().map(Words::as_str)
    }

    pub fn workout_count(&self) -> usize {
        self.workout_count
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryPage<'a> {
    workouts: &'a [HistoryWorkout],
    has_more: bool,
}

impl<'a> HistoryPage<'a> {
    pub fn new(workouts: &'a [HistoryWorkout], has_more: bool) -> HistoryPage<'a> {
        HistoryPage { workouts, has_more }
    }

    pub fn workouts(&self) -> &[HistoryWorkout] {
        self.workouts
    }

    pub fn has_more(&self) -> bool {
        self.has_more
    }
}

// The finished workouts a filter admits, newest first, and what can be said of them all.
#[derive(Clone, Debug, PartialEq)]
pub struct History(Vec<HistoryWorkout>);

impl History {
    pub fn new(found: Vec<HistoryWorkout>, filter: &HistoryFilter) -> History {
        let mut workouts: Vec<HistoryWorkout> =
            found.into_iter().filter(|workout| filter.admits(workout.logged())).collect();
        workouts.sort_by(|left, right| {
            let (left, right) = (left.workout(), right.workout());
            right.started_at().cmp(&left.started_at()).then_with(|| left.id().cmp(right.id()))
        });

        History(workouts)
    }

    pub fn workouts(&self) -> &[HistoryWorkout] {
        &self.0
    }

    pub fn into_workouts(self) -> Vec<HistoryWorkout> {
        self.0
    }

    pub fn page(&self, cursor: Option<&PageCursor>, limit: PageLimit) -> HistoryPage<'_> {
        let start = match cursor {
            Some(cursor) => self.0.partition_point(|workout| !cursor.precedes(workout.workout())),
            None => 0,
        };
        let rest = &self.0[start..];

        let page = &rest[..limit.count().min(rest.len())];

        HistoryPage::new(page, rest.len() > limit.count())
    }

    pub fn totals(&self) -> HistoryTotals {
        let workouts: Vec<&HistoryWorkout> = self.0.iter().collect();
        HistoryTotals::new(&workouts, None)
    }

    // The months the reader's own clock puts the workouts in, newest first.
    pub fn months(&self, zone: &dyn Zone) -> Vec<HistoryMonth> {
        let mut counts: BTreeMap<Month, usize> = BTreeMap::new();
        for workout in &self.0 {
            let month = Day::local(workout.workout().started_at(), zone).month();
            *counts.entry(month).or_default() += 1;
        }

        counts
            .into_iter()
            .rev()
            .map(|(month, workout_count)| HistoryMonth::new(month, workout_count))
            .collect()
    }

    // By name, scalar value by scalar value as the devices sort them, an unknown movement first.
    pub fn movements(&self) -> Vec<MovementFacet> {
        let mut facets: BTreeMap<&MovementId, MovementFacet> = BTreeMap::new();
        for workout in &self.0 {
            for id in workout.logged().movements() {
                facets
                    .entry(id)
                    .or_insert_with(|| {
                        MovementFacet::new(id.clone(), workout.movement(id).cloned())
                    })
                    .count_workout();
            }
        }

        let mut facets: Vec<MovementFacet> = facets.into_values().collect();
        facets.sort_by(|left, right| {
            left.name().cmp(&right.name()).then_with(|| left.id().cmp(right.id()))
        });
        facets
    }

    pub fn routines(&self) -> Vec<RoutineFacet> {
        let mut facets: BTreeMap<&RoutineId, RoutineFacet> = BTreeMap::new();
        for workout in &self.0 {
            let Some(id) = workout.workout().history_routine() else {
                continue;
            };
            facets
                .entry(id)
                .or_insert_with(|| {
                    let name = workout.workout().shown_name().map(str::to_owned);
                    RoutineFacet::new(id.clone(), name)
                })
                .count_workout();
        }

        let mut facets: Vec<RoutineFacet> = facets.into_values().collect();
        facets.sort_by(|left, right| {
            left.name().cmp(&right.name()).then_with(|| left.id().cmp(right.id()))
        });
        facets
    }

    pub fn progress(&self) -> Progress {
        let workouts: Vec<&LoggedWorkout> = self.0.iter().map(HistoryWorkout::logged).collect();
        Progress::new(&workouts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::SetId;
    use crate::movement::{Aliases, OwnMovement, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::Plan;
    use crate::values::{HeldLoad, Reps, SetNumber};
    use crate::workout::{ClosedBy, Finish};

    struct FixedZone(i32);

    impl Zone for FixedZone {
        fn offset_seconds(&self, _at: EpochMillis) -> i32 {
            self.0
        }
    }

    fn seeds() -> Seeds {
        let seed = |id: &str, name: &str| {
            SeedMovement::new(
                MovementId::new(id).unwrap(),
                Name::new(name),
                Pattern::Squat,
                Equipment::Barbell,
                Step::new(2.5).unwrap(),
                None,
            )
        };
        Seeds::new(vec![seed("squat", "Squat"), seed("press", "Bench press")])
    }

    // A finished workout with one set of five at 100 kg of each movement.
    fn workout(id: &str, at: i64, routine: Option<&str>, movements: &[&str]) -> LoggedWorkout {
        let started_at = EpochMillis::new(at.unsigned_abs());
        let id = WorkoutId::new(id).unwrap();
        let sets = movements
            .iter()
            .enumerate()
            .map(|(place, movement)| {
                LoggedSet::new(
                    SetId::new(&format!("{}-set-{place}", id.as_str())).unwrap(),
                    id.clone(),
                    MovementId::new(movement).unwrap(),
                    HeldLoad::new(100.0).unwrap(),
                    Reps::new(5).unwrap(),
                    started_at,
                )
            })
            .collect();

        let history_routine = routine.map(|routine| RoutineId::new(routine).unwrap());
        let finished = Workout::new(id, started_at)
            .with_routine(None, history_routine)
            .with_plan(Plan::new("Leg day".to_owned(), vec![]))
            .with_finish(Finish::new(started_at, Some(ClosedBy::Finish)));
        LoggedWorkout::new(finished, sets)
    }

    fn history(found: Vec<LoggedWorkout>, filter: &HistoryFilter) -> History {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let found =
            found.into_iter().map(|workout| HistoryWorkout::new(workout, &movements)).collect();
        History::new(found, filter)
    }

    fn whole() -> HistoryFilter {
        HistoryFilter::new(Period::WHOLE)
    }

    #[test]
    fn a_page_resumes_after_the_last_workout_even_among_ones_that_began_together() {
        let at = 1_800_000_000_000;
        let found = vec![
            workout("workout-1", at - 1, None, &[]),
            workout("workout-2", at, None, &[]),
            workout("workout-3", at, None, &[]),
            workout("workout-4", at + 1, None, &[]),
        ];
        let history = history(found, &whole());
        let limit = PageLimit::new(2).unwrap();
        let read = |cursor: Option<PageCursor>| {
            let page = history.page(cursor.as_ref(), limit);
            let ids: Vec<String> =
                page.workouts().iter().map(|row| row.workout().id().as_str().to_owned()).collect();
            (ids.join(" "), page.has_more())
        };

        let at = EpochMillis::new(1_800_000_000_000);
        let second = WorkoutId::new("workout-2").unwrap();
        assert_eq!(read(None), ("workout-4 workout-2".to_owned(), true));
        assert_eq!(
            read(Some(PageCursor::new(at, Some(second)).unwrap())),
            ("workout-3 workout-1".to_owned(), false)
        );
        assert_eq!(
            read(Some(PageCursor::new(at, None).unwrap())),
            ("workout-2 workout-3".to_owned(), true)
        );
    }

    #[test]
    fn a_filter_admits_finished_workouts_begun_in_its_range_that_hold_what_it_names() {
        let at = 1_800_000_000_000;
        let open = LoggedWorkout::new(
            Workout::new(
                WorkoutId::new("workout-5").unwrap(),
                EpochMillis::new(1_800_000_000_000),
            ),
            vec![],
        );
        let found = vec![
            workout("workout-1", at, Some("routine-1"), &["squat"]),
            workout("workout-2", at + 1, None, &["press"]),
            workout("workout-3", at + 2, Some("routine-1"), &["press"]),
            workout("workout-4", at + 3, None, &["squat"]),
            open,
        ];
        let admitted = |filter: HistoryFilter| {
            let history = history(found.clone(), &filter);
            let ids: Vec<&str> =
                history.workouts().iter().map(|row| row.workout().id().as_str()).collect();
            ids.join(" ")
        };

        let from = EpochMillis::new(1_800_000_000_001);
        let until = EpochMillis::new(1_800_000_000_003);
        let before = Period::new(EpochMillis::EPOCH, from).unwrap();
        let squat = MovementId::new("squat").unwrap();
        let routine = RoutineId::new("routine-1").unwrap();
        assert_eq!(admitted(whole()), "workout-4 workout-3 workout-2 workout-1");
        assert_eq!(
            admitted(whole().within(Period::new(from, until).unwrap())),
            "workout-3 workout-2"
        );
        assert_eq!(
            admitted(HistoryFilter::new(Period::new(from, until).unwrap()).within(before)),
            ""
        );
        assert_eq!(
            admitted(whole().with_movement(squat)),
            "workout-4 workout-1"
        );
        assert_eq!(
            admitted(whole().with_routine(routine)),
            "workout-3 workout-1"
        );
    }

    #[test]
    fn a_history_counts_everything_it_holds_and_groups_it_by_the_reader_s_months() {
        let new_year = 1_798_761_600_000;
        let found = vec![
            workout(
                "workout-1",
                new_year - 1,
                Some("routine-1"),
                &["squat", "press"],
            ),
            workout("workout-2", new_year, None, &["squat"]),
            workout("workout-3", new_year + 1, Some("routine-1"), &["squat"]),
        ];
        let history = history(found, &whole());

        let months = |offset: i32| -> Vec<(String, usize)> {
            let months = history.months(&FixedZone(offset));
            months.iter().map(|row| (row.month().text(), row.workout_count())).collect()
        };
        assert_eq!(
            months(0),
            [("2027-01".to_owned(), 2), ("2026-12".to_owned(), 1)]
        );
        assert_eq!(months(3_600), [("2027-01".to_owned(), 3)]);
        assert_eq!(months(-3_600), [("2026-12".to_owned(), 3)]);

        let totals = history.totals();
        assert_eq!(
            (
                totals.workout_count(),
                totals.set_count(),
                totals.rep_count(),
                totals.tonnage_kg()
            ),
            (3, 4, 20, Some(2_000.0))
        );

        let movements = history.movements();
        let movements: Vec<(Option<&str>, usize)> = movements
            .iter()
            .map(|facet| {
                (
                    facet.movement().map(HistoryMovement::name),
                    facet.workout_count(),
                )
            })
            .collect();
        assert_eq!(movements, [(Some("Bench press"), 1), (Some("Squat"), 3)]);

        let routines = history.routines();
        let routines: Vec<(&str, Option<&str>, usize)> = routines
            .iter()
            .map(|facet| (facet.id().as_str(), facet.name(), facet.workout_count()))
            .collect();
        assert_eq!(routines, [("routine-1", Some("Leg day"), 2)]);
    }

    #[test]
    fn a_history_lists_names_by_their_letters_values_as_the_devices_do() {
        let at = EpochMillis::new(1_800_000_000_000);
        let names = ["жим", "Élan", "press", "Zercher", "Bench"];
        let own = names.iter().enumerate().map(|(place, name)| {
            OwnMovement::new(
                MovementId::new(&format!("own-{place}")).unwrap(),
                Name::new(name),
                Pattern::Press,
                Equipment::Barbell,
                Step::new(2.5).unwrap(),
                Aliases::default(),
            )
        });
        let seeds = seeds();
        let movements = Movements::new(&seeds, own.collect(), vec![]);

        let performed = workout(
            "workout-1",
            at.millis() as i64,
            None,
            &["own-0", "own-1", "own-2", "own-3", "own-4", "forgotten"],
        );
        let history = History::new(vec![HistoryWorkout::new(performed, &movements)], &whole());
        let facets = history.movements();
        let read: Vec<Option<&str>> = facets.iter().map(MovementFacet::name).collect();
        assert_eq!(
            read,
            [
                None,
                Some("Bench"),
                Some("Zercher"),
                Some("press"),
                Some("Élan"),
                Some("жим")
            ]
        );
    }

    #[test]
    fn a_routine_goes_by_the_name_of_its_newest_workout_and_sets_of_one_instant_by_their_ids() {
        let at = 1_800_000_000_000;
        let named =
            |workout: LoggedWorkout, name: &str| {
                let own = workout.workout().clone().with_plan(Plan::new(name.to_owned(), vec![]));
                let sets =
                    workout.sets().iter().rev().zip(1..).map(|(set, count)| {
                        set.clone().with_number(SetNumber::new(count).unwrap())
                    });
                LoggedWorkout::new(own, sets.collect())
            };
        let found = vec![
            named(
                workout("workout-1", at, Some("routine-1"), &["squat"]),
                "Leg day",
            ),
            named(
                workout("workout-3", at + 2, Some("routine-1"), &["press", "squat"]),
                "Squat day",
            ),
            named(
                workout("workout-2", at + 1, Some("routine-1"), &["squat"]),
                "Lower body",
            ),
        ];

        let history = history(found, &whole());
        let routines = history.routines();
        assert_eq!(routines[0].name(), Some("Squat day"));

        let sets = history.workouts()[0].sets();
        let read: Vec<(&str, Option<u32>)> = sets
            .iter()
            .map(|set| (set.id().as_str(), set.number().map(SetNumber::count)))
            .collect();
        assert_eq!(
            read,
            [("workout-3-set-0", Some(2)), ("workout-3-set-1", Some(1))]
        );
    }

    #[test]
    fn a_question_past_what_the_log_can_answer_says_what_it_asked() {
        let at = EpochMillis::new(1_800_000_000_000);
        let past_end = EpochMillis::new(EpochMillis::MAX.millis() + 1);
        let refusals = [
            Period::new(at, at).unwrap_err().to_string(),
            Period::new(at, past_end).unwrap_err().to_string(),
            PageCursor::new(past_end, None).unwrap_err().to_string(),
            PageLimit::new(0).unwrap_err().to_string(),
            PageLimit::new(201).unwrap_err().to_string(),
        ];

        assert_eq!(
            refusals,
            [
                "a range from 1800000000000 until 1800000000000 holds no instant",
                "the log ends at 253402300799000 at the latest, and 253402300799001 is after it",
                "the log ends at 253402300799000 at the latest, and 253402300799001 is after it",
                "a page is 1 to 200 long, and 0 is not",
                "a page is 1 to 200 long, and 201 is not",
            ]
        );
    }
}
