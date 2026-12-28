use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::time::Duration;

use crate::errors::{Refusal, ValueError};
use crate::ids::{MovementId, RoutineId, SetId, WorkoutId};
use crate::plan::{Plan, PlanEntry};
use crate::time::EpochMillis;
use crate::values::{HeldLoad, Reps, Revision, SetNumber, Words};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosedBy {
    Finish,
    Stale,
}

impl ClosedBy {
    pub fn all() -> [ClosedBy; 2] {
        [ClosedBy::Finish, ClosedBy::Stale]
    }

    pub fn name(self) -> &'static str {
        match self {
            ClosedBy::Finish => "finish",
            ClosedBy::Stale => "stale",
        }
    }
}

// A workout's end. An old one may not say who closed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finish {
    at: EpochMillis,
    closed_by: Option<ClosedBy>,
}

impl Finish {
    pub fn new(at: EpochMillis, closed_by: Option<ClosedBy>) -> Finish {
        Finish { at, closed_by }
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }

    pub fn closed_by(&self) -> Option<ClosedBy> {
        self.closed_by
    }

    pub fn is_stale(&self) -> bool {
        match self.closed_by {
            Some(ClosedBy::Stale) => true,
            Some(ClosedBy::Finish) | None => false,
        }
    }

    // A stale close was the server's guess, so what the lifter did within four hours after it still belongs to the workout.
    pub fn allows(&self, at: EpochMillis) -> bool {
        self.is_stale() && at <= self.at.after(Workout::STALE_AFTER)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workout {
    id: WorkoutId,
    started_at: EpochMillis,
    finish: Option<Finish>,
    routine: Option<RoutineId>,
    history_routine: Option<RoutineId>,
    plan: Option<Plan>,
    plan_revision: Option<Revision>,
    display_name: Option<Words>,
}

impl Workout {
    pub const STALE_AFTER: Duration = Duration::from_secs(4 * 60 * 60);

    pub fn new(id: WorkoutId, started_at: EpochMillis) -> Workout {
        Workout {
            id,
            started_at,
            finish: None,
            routine: None,
            history_routine: None,
            plan: None,
            plan_revision: None,
            display_name: None,
        }
    }

    pub fn id(&self) -> &WorkoutId {
        &self.id
    }

    pub fn started_at(&self) -> EpochMillis {
        self.started_at
    }

    pub fn finish(&self) -> Option<Finish> {
        self.finish
    }

    pub fn is_open(&self) -> bool {
        self.finish.is_none()
    }

    // The routine it was started from while that routine lives; the history's link outlasts it.
    pub fn routine(&self) -> Option<&RoutineId> {
        self.routine.as_ref()
    }

    pub fn history_routine(&self) -> Option<&RoutineId> {
        self.history_routine.as_ref()
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }

    pub fn planned(&self) -> &[PlanEntry] {
        self.plan.as_ref().map_or(&[], Plan::entries)
    }

    // A plan no one revised stands at the first revision, whether the record says so or not.
    pub fn plan_revision(&self) -> Revision {
        self.plan_revision.unwrap_or(Revision::FIRST)
    }

    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_ref().map(Words::as_str)
    }

    // The name it is shown by: the one a correction gave it, a blank one included, else its plan's.
    pub fn shown_name(&self) -> Option<&str> {
        self.display_name().or(self.plan.as_ref().map(Plan::routine_name))
    }

    // The log's order: by start, workouts that began together by id.
    pub fn compare_start(&self, other: &Workout) -> Ordering {
        self.started_at.cmp(&other.started_at).then_with(|| self.id.cmp(&other.id))
    }

    pub fn span(&self) -> Option<Span> {
        self.finish.map(|finish| Span::new(self.started_at, finish.at))
    }

    // Whether what the lifter did at an instant still belongs to this workout.
    pub fn continues(&self, at: EpochMillis) -> bool {
        self.finish.is_none_or(|finish| finish.allows(at))
    }

    pub fn with_started_at(self, started_at: EpochMillis) -> Workout {
        Workout { started_at, ..self }
    }

    pub fn with_finish(self, finish: Finish) -> Workout {
        Workout {
            finish: Some(finish),
            ..self
        }
    }

    pub fn with_routine(
        self,
        routine: Option<RoutineId>,
        history_routine: Option<RoutineId>,
    ) -> Workout {
        Workout {
            routine,
            history_routine,
            ..self
        }
    }

    pub fn without_routine(self) -> Workout {
        Workout {
            routine: None,
            ..self
        }
    }

    pub fn with_plan(self, plan: Plan) -> Workout {
        Workout {
            plan: Some(plan),
            ..self
        }
    }

    pub fn with_plan_revision(self, plan_revision: Revision) -> Workout {
        Workout {
            plan_revision: Some(plan_revision),
            ..self
        }
    }

    pub fn with_display_name(self, display_name: Option<String>) -> Workout {
        Workout {
            display_name: display_name.map(Words::new),
            ..self
        }
    }
}

// The time a workout took, from its start to its finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    started_at: EpochMillis,
    finished_at: EpochMillis,
}

impl Span {
    const SHORTEST: Duration = Duration::from_millis(1);

    pub fn new(started_at: EpochMillis, finished_at: EpochMillis) -> Span {
        Span {
            started_at,
            finished_at,
        }
    }

    pub fn started_at(&self) -> EpochMillis {
        self.started_at
    }

    pub fn finished_at(&self) -> EpochMillis {
        self.finished_at
    }

    // As a person is told it: the shortest workout took one.
    pub fn whole_minutes(&self) -> u32 {
        let minutes = self.finished_at.since(self.started_at).as_secs() / 60;

        u32::try_from(minutes).unwrap_or(u32::MAX).max(1)
    }

    // A workout of no length still takes up its first millisecond.
    pub fn crosses(&self, other: &Span) -> bool {
        let end = self.finished_at.max(self.started_at.after(Span::SHORTEST));
        let other_end = other.finished_at.max(other.started_at.after(Span::SHORTEST));

        self.started_at < other_end && other.started_at < end
    }

    pub fn refuse_impossible(&self, now: EpochMillis) -> Result<(), Refusal> {
        if self.finished_at < self.started_at {
            return Err(Refusal::FinishBeforeStart {
                started_at: self.started_at,
                finished_at: self.finished_at,
            });
        }
        if self.finished_at > now {
            return Err(Refusal::FinishAhead {
                finished_at: self.finished_at,
                now,
            });
        }

        Ok(())
    }

    pub fn refuse_outside(&self, set: &SetId, completed_at: EpochMillis) -> Result<(), Refusal> {
        if completed_at < self.started_at || completed_at > self.finished_at {
            return Err(Refusal::SetOutsideWorkout {
                set: set.clone(),
                completed_at,
                started_at: self.started_at,
                finished_at: self.finished_at,
            });
        }

        Ok(())
    }

    // Of the other finished workouts it crosses, the refusal names the one that started first, then the lowest id.
    pub fn refuse_overlap(&self, own: &WorkoutId, workouts: &[Workout]) -> Result<(), Refusal> {
        let crossed = workouts
            .iter()
            .filter(|workout| workout.id != *own)
            .filter(|workout| workout.span().is_some_and(|other| self.crosses(&other)))
            .min_by_key(|workout| (workout.started_at, &workout.id));

        match crossed {
            Some(workout) => Err(Refusal::WorkoutOverlap {
                crossed: workout.id.clone(),
            }),
            None => Ok(()),
        }
    }
}

// A set as the log counts it, which is what `gym.sets` holds: whoever needs its note reads a `NotedSet`.
#[derive(Clone, Debug, PartialEq)]
pub struct LoggedSet {
    id: SetId,
    workout: WorkoutId,
    movement: MovementId,
    number: Option<SetNumber>,
    load: HeldLoad,
    reps: Reps,
    completed_at: EpochMillis,
}

impl LoggedSet {
    pub fn new(
        id: SetId,
        workout: WorkoutId,
        movement: MovementId,
        load: HeldLoad,
        reps: Reps,
        completed_at: EpochMillis,
    ) -> LoggedSet {
        LoggedSet {
            id,
            workout,
            movement,
            number: None,
            load,
            reps,
            completed_at,
        }
    }

    pub fn id(&self) -> &SetId {
        &self.id
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    // Absent until the server has numbered it.
    pub fn number(&self) -> Option<SetNumber> {
        self.number
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn completed_at(&self) -> EpochMillis {
        self.completed_at
    }

    // Its place in a workout: the order the sets were done in, ties by id.
    pub fn place(&self) -> (EpochMillis, &SetId) {
        (self.completed_at, &self.id)
    }

    pub fn with_number(self, number: SetNumber) -> LoggedSet {
        LoggedSet {
            number: Some(number),
            ..self
        }
    }

    pub fn with_load(self, load: HeldLoad) -> LoggedSet {
        LoggedSet { load, ..self }
    }

    pub fn with_reps(self, reps: Reps) -> LoggedSet {
        LoggedSet { reps, ..self }
    }

    pub fn with_completed_at(self, completed_at: EpochMillis) -> LoggedSet {
        LoggedSet {
            completed_at,
            ..self
        }
    }
}

// A set with what was noted of it, as a person or an agent logs one.
#[derive(Clone, Debug, PartialEq)]
pub struct NotedSet {
    set: LoggedSet,
    note: Words,
}

impl NotedSet {
    pub const NOTE_BYTES: RangeInclusive<usize> = 0..=4_000;

    pub fn new(set: LoggedSet, note: String) -> NotedSet {
        NotedSet {
            set,
            note: Words::new(note),
        }
    }

    // A note a door is given, kept letter for letter, as every client keeps one.
    pub fn entered(set: LoggedSet, note: &str) -> Result<NotedSet, ValueError> {
        let note = Words::new(note.to_owned());
        let note = note.within_bytes("a set's note", NotedSet::NOTE_BYTES)?;

        Ok(NotedSet { set, note })
    }

    pub fn set(&self) -> &LoggedSet {
        &self.set
    }

    pub fn note(&self) -> &str {
        self.note.as_str()
    }

    pub fn with_number(self, number: SetNumber) -> NotedSet {
        NotedSet {
            set: self.set.with_number(number),
            ..self
        }
    }
}

// A workout with every set logged into it, in the order they were done, ties by id.
#[derive(Clone, Debug, PartialEq)]
pub struct LoggedWorkout {
    workout: Workout,
    sets: Vec<LoggedSet>,
}

impl LoggedWorkout {
    pub const FEWEST_SETS: usize = 4;

    pub fn new(workout: Workout, found: Vec<LoggedSet>) -> LoggedWorkout {
        let mut sets: Vec<LoggedSet> =
            found.into_iter().filter(|set| set.workout == workout.id).collect();
        sets.sort_by(|left, right| left.place().cmp(&right.place()));

        LoggedWorkout { workout, sets }
    }

    // Every workout with the sets that are its own.
    pub fn all(workouts: Vec<Workout>, sets: Vec<LoggedSet>) -> Vec<LoggedWorkout> {
        let mut own_sets: BTreeMap<WorkoutId, Vec<LoggedSet>> = BTreeMap::new();
        for set in sets {
            own_sets.entry(set.workout.clone()).or_default().push(set);
        }

        workouts
            .into_iter()
            .map(|workout| {
                let sets = own_sets.remove(&workout.id).unwrap_or_default();
                LoggedWorkout::new(workout, sets)
            })
            .collect()
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn id(&self) -> &WorkoutId {
        &self.workout.id
    }

    pub fn sets(&self) -> &[LoggedSet] {
        &self.sets
    }

    // Too short a workout to say anything of itself: it earns no record and is compared with none.
    pub fn is_slight(&self) -> bool {
        self.sets.len() < LoggedWorkout::FEWEST_SETS
    }

    pub fn movement_sets(&self, movement: &MovementId) -> Vec<&LoggedSet> {
        self.sets.iter().filter(|set| set.movement == *movement).collect()
    }

    pub fn has_logged(&self, movement: &MovementId) -> bool {
        self.sets.iter().any(|set| set.movement == *movement)
    }

    // The movements it holds, in the order they were first done.
    pub fn movements(&self) -> Vec<&MovementId> {
        let mut movements = Vec::new();
        for set in &self.sets {
            if !movements.contains(&&set.movement) {
                movements.push(&set.movement);
            }
        }
        movements
    }

    // The instant of its last set, or of its start while it holds none.
    pub fn last_activity(&self) -> EpochMillis {
        self.sets.last().map_or(self.workout.started_at, LoggedSet::completed_at)
    }

    // When a set logged now is done: after every one before it, though the clock has not moved past them.
    pub fn next_instant(&self, now: EpochMillis) -> EpochMillis {
        match self.sets.last() {
            Some(last) => now.max(last.completed_at.after(Duration::from_millis(1))),
            None => now,
        }
    }

    pub fn is_stale(&self, now: EpochMillis) -> bool {
        self.workout.is_open() && self.last_activity().after(Workout::STALE_AFTER) <= now
    }

    // Whether its plan takes no more revisions: it is over, or stale enough to be.
    pub fn is_closed(&self, now: EpochMillis) -> bool {
        !self.workout.is_open() || self.is_stale(now)
    }

    // The finish the server gives an open workout nothing was logged into for four hours, at its last activity.
    pub fn stale_finish(&self, now: EpochMillis) -> Option<Finish> {
        self.is_stale(now).then(|| Finish::new(self.last_activity(), Some(ClosedBy::Stale)))
    }

    pub fn with_finish(self, finish: Finish) -> LoggedWorkout {
        LoggedWorkout {
            workout: self.workout.with_finish(finish),
            ..self
        }
    }

    // Whether no one finished it. An old workout that does not say is read by its finish landing on its last activity.
    pub fn closed_itself(&self) -> bool {
        let Some(finish) = self.workout.finish else {
            return false;
        };

        match finish.closed_by {
            Some(ClosedBy::Stale) => true,
            Some(ClosedBy::Finish) => false,
            None => finish.at == self.last_activity(),
        }
    }

    // The first movement with a logged set, in the order the two plans name movements, whose lines differ between them.
    pub fn first_logged_change<'a>(&'a self, revised: &'a [PlanEntry]) -> Option<&'a MovementId> {
        let planned = self.workout.planned();
        let lines_differ = |movement: &MovementId| {
            let before = planned.iter().filter(|entry| entry.movement() == movement);
            let after = revised.iter().filter(|entry| entry.movement() == movement);
            !before.eq(after)
        };

        planned
            .iter()
            .chain(revised)
            .map(PlanEntry::movement)
            .find(|movement| self.has_logged(movement) && lines_differ(movement))
    }
}

// A workout whole, for who reads what was noted of its sets: every one with its note, in the order they were done.
#[derive(Clone, Debug, PartialEq)]
pub struct NotedWorkout {
    workout: Workout,
    sets: Vec<NotedSet>,
}

impl NotedWorkout {
    pub fn new(workout: Workout, found: Vec<NotedSet>) -> NotedWorkout {
        let mut sets: Vec<NotedSet> =
            found.into_iter().filter(|noted| noted.set.workout == workout.id).collect();
        sets.sort_by(|left, right| left.set.place().cmp(&right.set.place()));

        NotedWorkout { workout, sets }
    }

    pub fn id(&self) -> &WorkoutId {
        &self.workout.id
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn sets(&self) -> &[NotedSet] {
        &self.sets
    }

    pub fn movement_sets(&self, movement: &MovementId) -> Vec<&NotedSet> {
        self.sets.iter().filter(|noted| noted.set.movement == *movement).collect()
    }

    // The workout as the log counts it.
    pub fn logged(&self) -> LoggedWorkout {
        LoggedWorkout {
            workout: self.workout.clone(),
            sets: self.sets.iter().map(|noted| noted.set.clone()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{SetTarget, Targets};
    use crate::values::TargetReps;

    fn at(minutes: u64) -> EpochMillis {
        EpochMillis::new(1_800_000_000_000).after(Duration::from_secs(minutes * 60))
    }

    fn workout(id: &str, started_at: EpochMillis) -> Workout {
        Workout::new(WorkoutId::new(id).unwrap(), started_at)
    }

    fn finished(id: &str, started_at: EpochMillis, finished_at: EpochMillis) -> Workout {
        workout(id, started_at).with_finish(Finish::new(finished_at, Some(ClosedBy::Finish)))
    }

    fn set(id: &str, workout: &str, movement: &str, completed_at: EpochMillis) -> LoggedSet {
        LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new(workout).unwrap(),
            MovementId::new(movement).unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            completed_at,
        )
    }

    fn line(movement: &str, reps: i64) -> PlanEntry {
        let target = SetTarget::new(Some(TargetReps::new(reps).unwrap()), None);
        PlanEntry::new(
            MovementId::new(movement).unwrap(),
            Targets::new(Some(vec![target]), None),
        )
    }

    #[test]
    fn an_overlap_names_the_crossing_workout_that_started_first_then_the_lowest_id() {
        let own = WorkoutId::new("workout-own").unwrap();
        let workouts = [
            finished("workout-late", at(30), at(50)),
            finished("workout-early-b", at(10), at(20)),
            finished("workout-early-a", at(10), at(15)),
            finished("workout-before", at(0), at(5)),
        ];

        let refusal = Span::new(at(5), at(60)).refuse_overlap(&own, &workouts).unwrap_err();
        assert_eq!(
            refusal,
            Refusal::WorkoutOverlap {
                crossed: WorkoutId::new("workout-early-a").unwrap()
            }
        );
        assert_eq!(refusal.code(), "session-overlap");

        assert_eq!(
            Span::new(at(20), at(30)).refuse_overlap(&own, &workouts),
            Ok(())
        );
    }

    #[test]
    fn an_overlap_counts_neither_the_workout_itself_nor_an_open_one() {
        let own = WorkoutId::new("workout-own").unwrap();
        let workouts = [
            finished("workout-own", at(0), at(60)),
            workout("workout-open", at(10)),
        ];

        assert_eq!(
            Span::new(at(0), at(60)).refuse_overlap(&own, &workouts),
            Ok(())
        );
    }

    #[test]
    fn a_workout_of_no_length_takes_up_its_first_millisecond() {
        let instant = Span::new(at(10), at(10));

        assert!(instant.crosses(&Span::new(at(10), at(10))));
        assert!(instant.crosses(&Span::new(at(10), at(20))));
        assert!(instant.crosses(&Span::new(at(0), at(10).after(Duration::from_millis(1)))));
        assert!(!instant.crosses(&Span::new(at(0), at(10))));
        assert!(!instant.crosses(&Span::new(at(10).after(Duration::from_millis(1)), at(20))));
    }

    #[test]
    fn an_open_workout_is_stale_four_hours_after_its_last_set_or_its_start() {
        let unlogged = LoggedWorkout::new(workout("workout-1", at(0)), vec![]);
        let logged = LoggedWorkout::new(
            workout("workout-1", at(0)),
            vec![
                set("set-late", "workout-1", "squat", at(30)),
                set("set-early", "workout-1", "squat", at(10)),
                set("set-foreign", "workout-2", "squat", at(200)),
            ],
        );

        assert_eq!(unlogged.stale_finish(at(239)), None);
        assert_eq!(
            unlogged.stale_finish(at(240)),
            Some(Finish::new(at(0), Some(ClosedBy::Stale)))
        );
        assert_eq!(logged.stale_finish(at(269)), None);
        assert_eq!(
            logged.stale_finish(at(270)),
            Some(Finish::new(at(30), Some(ClosedBy::Stale)))
        );

        let over = logged.with_finish(Finish::new(at(30), Some(ClosedBy::Finish)));
        assert_eq!(over.stale_finish(at(270)), None);
        assert!(over.is_closed(at(31)));
    }

    #[test]
    fn a_workout_continues_while_open_and_for_four_hours_after_a_stale_close_alone() {
        let open = workout("workout-1", at(0));
        let stale = open.clone().with_finish(Finish::new(at(30), Some(ClosedBy::Stale)));
        let done = open.clone().with_finish(Finish::new(at(30), Some(ClosedBy::Finish)));
        let unsaid = open.clone().with_finish(Finish::new(at(30), None));

        assert!(open.continues(at(1_000)));
        assert!(stale.continues(at(270)));
        assert!(!stale.continues(at(270).after(Duration::from_millis(1))));
        assert!(!done.continues(at(20)));
        assert!(!unsaid.continues(at(20)));
    }

    #[test]
    fn a_workout_that_does_not_say_who_closed_it_closed_itself_when_it_ends_at_its_last_set() {
        let sets = vec![set("set-only", "workout-1", "squat", at(30))];
        let ended = |minutes: u64, closed_by: Option<ClosedBy>| {
            let workout =
                workout("workout-1", at(0)).with_finish(Finish::new(at(minutes), closed_by));
            LoggedWorkout::new(workout, sets.clone()).closed_itself()
        };

        assert!(ended(30, None));
        assert!(!ended(31, None));
        assert!(!ended(30, Some(ClosedBy::Finish)));
        assert!(ended(31, Some(ClosedBy::Stale)));
        assert!(!LoggedWorkout::new(workout("workout-1", at(0)), sets.clone()).closed_itself());
    }

    #[test]
    fn a_logged_change_names_the_first_logged_movement_whose_lines_differ() {
        let plan = Plan::new(
            "Big day".to_string(),
            vec![line("squat", 5), line("press", 5)],
        );
        let logged = LoggedWorkout::new(
            workout("workout-1", at(0)).with_plan(plan),
            vec![
                set("set-press", "workout-1", "press", at(10)),
                set("set-dip-1", "workout-1", "dip", at(20)),
            ],
        );
        let press = MovementId::new("press").unwrap();
        let dip = MovementId::new("dip").unwrap();

        let reordered = [line("press", 5), line("squat", 8)];
        let retargeted = [line("dip", 5), line("press", 8)];
        let added = [line("squat", 5), line("press", 5), line("dip", 5)];
        assert_eq!(logged.first_logged_change(&reordered), None);
        assert_eq!(logged.first_logged_change(&retargeted), Some(&press));
        assert_eq!(logged.first_logged_change(&added), Some(&dip));
    }
}
