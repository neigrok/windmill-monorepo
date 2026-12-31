use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::movement::Movement;
use product_gym::plan::{Plan, PlanEntry, Targets};
use product_gym::reads::last_time::LastTime;
use product_gym::reads::prefill::Prefill;
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, RestSeconds, TargetReps};
use product_gym::workout::{LoggedSet, LoggedWorkout, NotedSet, NotedWorkout, Workout};
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::Catalogue;
use crate::errors::ReadError;
use crate::history::unsent::UnsentSets;
use crate::records::GymView;
use crate::rest::RestPreference;
use crate::workout::log::HeldLog;
use crate::workout::rack_set::RackSet;
use crate::workout::walk::Walk;

// What a plan asks of a set: the load, none where nobody planned one and the movement was never lifted before, and the reps, none for as many as go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    load: Option<HeldLoad>,
    reps: Option<TargetReps>,
}

impl Aim {
    pub fn load(&self) -> Option<HeldLoad> {
        self.load
    }

    pub fn reps(&self) -> Option<TargetReps> {
        self.reps
    }
}

// A set still to lift, by its number among the sets of its movement, counted from one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetAhead {
    number: usize,
    aim: Option<Aim>,
}

impl SetAhead {
    pub fn number(&self) -> usize {
        self.number
    }

    // None where the plan asks for no such set.
    pub fn aim(&self) -> Option<&Aim> {
        self.aim.as_ref()
    }
}

// One movement of an open workout: what was lifted of it, and what the next sets start from.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutMovement {
    id: MovementId,
    movement: Option<Movement>,
    line: Option<PlanEntry>,
    sets: Vec<NotedSet>,
    last_time: Option<LastTime>,
    rest: Option<RestSeconds>,
    dialled: Option<RackSet>,
}

impl WorkoutMovement {
    // Beside the rest the person set for a movement that has none of its own.
    pub fn new(
        id: &MovementId,
        workout: &NotedWorkout,
        catalogue: &Catalogue,
        preferred_rest: Option<RestSeconds>,
    ) -> WorkoutMovement {
        let line = workout.workout().planned().iter().find(|line| line.movement() == id);
        let own_rest = line.and_then(|line| line.targets().rest());

        WorkoutMovement {
            id: id.clone(),
            movement: catalogue.find(id).cloned(),
            line: line.cloned(),
            sets: workout.movement_sets(id).into_iter().cloned().collect(),
            last_time: None,
            rest: own_rest.or(preferred_rest),
            dialled: None,
        }
    }

    // With the next set as the person has changed it, where that is one of this movement.
    pub fn with_dialled(
        self,
        dialled: Option<&RackSet>,
        logged: &LoggedWorkout,
    ) -> WorkoutMovement {
        let own = dialled.filter(|set| *set.movement() == self.id && set.waits(logged));

        WorkoutMovement {
            dialled: own.cloned(),
            ..self
        }
    }

    pub fn id(&self) -> &MovementId {
        &self.id
    }

    // None where the gym has no such movement any more.
    pub fn movement(&self) -> Option<&Movement> {
        self.movement.as_ref()
    }

    // None where no plan asks for it.
    pub fn line(&self) -> Option<&PlanEntry> {
        self.line.as_ref()
    }

    // In the order they were done.
    pub fn sets(&self) -> &[NotedSet] {
        &self.sets
    }

    // None where it was never lifted before.
    pub fn last_time(&self) -> Option<&LastTime> {
        self.last_time.as_ref()
    }

    // How long to rest before its next set, none where nobody said.
    pub fn rest(&self) -> Option<RestSeconds> {
        self.rest
    }

    // How many sets its plan asks for, none where it leaves them to the lifter.
    pub fn planned_sets(&self) -> Option<usize> {
        let sets = self.line.as_ref()?.targets().sets()?;

        Some(sets.len()).filter(|count| *count > 0)
    }

    pub fn is_done(&self) -> bool {
        self.planned_sets().is_some_and(|planned| self.sets.len() >= planned)
    }

    // Whether its line may be asked something else, or go. Once a set is logged it stands as it was lifted.
    pub fn may_change(&self) -> bool {
        self.line.is_some() && self.sets.is_empty()
    }

    // The next set, with the numbers it starts from.
    pub fn next_set(&self) -> RackSet {
        if let Some(dialled) = &self.dialled {
            return dialled.clone();
        }

        let just_logged = self.sets.last().map(NotedSet::set);
        let lifted = self.sets.len();
        let start = Prefill::new(lifted, just_logged, &self.targets(), self.past_sets());
        RackSet::new(self.id.clone(), lifted + 1, start.load(), start.reps())
    }

    // The sets still to lift, the current one first. There is always one: past its plan a movement goes on for as long as the lifter does.
    pub fn ahead(&self) -> Vec<SetAhead> {
        let lifted = self.sets.len();
        let targets = self.targets();
        let asked = targets.sets().unwrap_or_default().iter().enumerate().skip(lifted);
        // The phone holds the whole log, so the last time is read wherever there was one.
        let loads = Prefill::expected_loads(lifted, &targets, Some(self.past_sets()));

        let planned = asked.zip(loads).map(|((place, target), expected)| {
            let is_told = target.load().is_some() || self.last_time.is_some();
            let aim = Aim {
                load: expected.filter(|_| is_told),
                reps: target.reps(),
            };
            SetAhead {
                number: place + 1,
                aim: Some(aim),
            }
        });
        let mut ahead: Vec<SetAhead> = planned.collect();
        if ahead.is_empty() {
            ahead.push(SetAhead {
                number: lifted + 1,
                aim: None,
            });
        }
        ahead
    }

    fn targets(&self) -> Targets {
        self.line.as_ref().map(|line| line.targets().clone()).unwrap_or_default()
    }

    fn past_sets(&self) -> &[NotedSet] {
        self.last_time.as_ref().map(LastTime::sets).unwrap_or_default()
    }
}

// The workout a person is in.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenWorkout {
    workout: Workout,
    movements: Vec<WorkoutMovement>,
    selected: Option<MovementId>,
    is_hidden: bool,
    last_set: Option<LoggedSet>,
    unsent: UnsentSets,
}

impl OpenWorkout {
    // None where none is open. One that nobody touched for four hours has closed itself.
    pub fn read(
        store: &mut LentStore<'_, '_>,
        view: &GymView,
        log: &HeldLog,
        catalogue: &Catalogue,
    ) -> Result<Option<OpenWorkout>, ReadError> {
        let Some(open) = log.open() else {
            return Ok(None);
        };

        let walk = Walk::read(store, open.workout().id())?;
        let preferred_rest = RestPreference::shown(view)?.rest();
        Ok(Some(OpenWorkout::new(
            &log.drawn().noted(open.workout()),
            walk,
            catalogue,
            preferred_rest,
        )))
    }

    pub fn new(
        workout: &NotedWorkout,
        walk: Walk,
        catalogue: &Catalogue,
        preferred_rest: Option<RestSeconds>,
    ) -> OpenWorkout {
        let logged = workout.logged();
        let walk = walk.beside(&logged);
        let movements = walk
            .order()
            .iter()
            .map(|id| WorkoutMovement::new(id, workout, catalogue, preferred_rest))
            .map(|movement| movement.with_dialled(walk.dialled(), &logged));

        OpenWorkout {
            workout: workout.workout().clone(),
            movements: movements.collect(),
            selected: walk.selected().cloned(),
            is_hidden: walk.is_hidden(),
            last_set: workout.sets().last().map(|noted| noted.set().clone()),
            unsent: UnsentSets::default(),
        }
    }

    // With the last time of each movement among these workouts.
    pub fn with_last_times(self, workouts: &[NotedWorkout]) -> OpenWorkout {
        let movements = self.movements.into_iter().map(|movement| WorkoutMovement {
            last_time: LastTime::new(&movement.id, workouts),
            ..movement
        });

        OpenWorkout {
            movements: movements.collect(),
            ..self
        }
    }

    // With the sets marked that something keeps on this phone.
    pub fn with_unsent(self, unsent: UnsentSets) -> OpenWorkout {
        OpenWorkout { unsent, ..self }
    }

    pub fn id(&self) -> &WorkoutId {
        self.workout.id()
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.workout.plan()
    }

    // In the order the person goes through them.
    pub fn movements(&self) -> &[WorkoutMovement] {
        &self.movements
    }

    // The movement they are at, none while the workout has none.
    pub fn selected(&self) -> Option<&MovementId> {
        self.selected.as_ref()
    }

    // When the rest under way began, none before the first set.
    pub fn resting_since(&self) -> Option<EpochMillis> {
        self.last_set.as_ref().map(LoggedSet::completed_at)
    }

    // When it closes by itself, unless something is done in it before.
    pub fn closes_at(&self) -> EpochMillis {
        let last_activity = self.resting_since().unwrap_or(self.workout.started_at());

        last_activity.after(Workout::STALE_AFTER)
    }

    // The sets of it that the account does not have as they stand here, in the order of its movements.
    pub fn unsent_sets(&self) -> Vec<&SetId> {
        self.set_ids().filter(|id| self.unsent.holds(id)).collect()
    }

    pub fn set_ids(&self) -> impl Iterator<Item = &SetId> {
        let sets = self.movements.iter().flat_map(WorkoutMovement::sets);
        sets.map(|noted| noted.set().id())
    }

    // Whether they have put it out of their sight, which ends nothing.
    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::workout::log::HeldLog;

    // The movement a case asks of, beside the workout of today where it names one, and beside the last time before it.
    fn asked_movement(asked: &Json) -> MovementId {
        let id = asked.as_str().or(Case::text(asked, "exerciseId")).unwrap();
        MovementId::new(id).unwrap()
    }

    fn lifted_today(asked: &Json, log: &HeldLog, movement: &MovementId) -> Vec<NotedSet> {
        let Some(today) = Case::text(asked, "todaySessionId") else {
            return Vec::new();
        };

        let today = WorkoutId::new(today).unwrap();
        let workout = log.drawn().find(&today).unwrap().workout();
        log.drawn().noted(workout).movement_sets(movement).into_iter().cloned().collect()
    }

    fn millis(asked: &Json, name: &str) -> Duration {
        Duration::from_millis(asked.get(name).unwrap().as_number().unwrap().safe_count().unwrap())
    }

    #[test]
    fn a_movement_starts_from_what_the_shared_cases_say() {
        let reads = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/training-reads.json"
        ));
        let plans = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/workout-plan-actions.json"
        ));

        let mut answered: BTreeMap<&str, usize> = BTreeMap::new();
        for case in reads.cases().into_iter().chain(plans.cases()) {
            let name = case.name();
            let asked = case.asked();

            match case.verb() {
                "Prefill" => {
                    let movement = asked_movement(asked);
                    let log = case.held_log();
                    let last_time = LastTime::new(&movement, &log.workouts());
                    let today = lifted_today(asked, &log, &movement);
                    let prefill = Prefill::new(
                        today.len(),
                        today.last().map(NotedSet::set),
                        &Case::targets(asked),
                        last_time.as_ref().map(LastTime::sets).unwrap_or_default(),
                    );

                    let expected = case.result().unwrap();
                    let expected = |name: &str| expected.get(name).unwrap().as_number().unwrap();
                    assert_eq!(prefill.load().kg(), expected("weightKg").get(), "{name}");
                    let reps = f64::from(prefill.reps().count());
                    assert_eq!(reps, expected("reps").get(), "{name}");
                }
                "ExpectedLoads" => {
                    let movement = asked_movement(asked);
                    let log = case.held_log();
                    let last_time = LastTime::new(&movement, &log.workouts());
                    // What the phone holds is all there is until something else is synced to it.
                    let is_whole = !name.contains("unread last time");
                    let sets = last_time.as_ref().map(LastTime::sets).unwrap_or_default();
                    let loads = Prefill::expected_loads(
                        lifted_today(asked, &log, &movement).len(),
                        &Case::targets(asked),
                        is_whole.then_some(sets),
                    );

                    let expected = case.result().unwrap().as_array().unwrap().iter();
                    let expected = expected.map(|load| load.as_number().map(|load| load.get()));
                    let expected: Vec<Option<f64>> = expected.collect();
                    let loads = loads.into_iter().map(|load| load.map(HeldLoad::kg));
                    assert_eq!(loads.collect::<Vec<_>>(), expected, "{name}");
                }
                "RestTarget" => {
                    let rest = Case::targets(asked).rest().or(case.rest().rest());
                    let is_over = rest.map(|rest| rest.is_over(millis(asked, "sinceMs")));

                    let expected = case.result().unwrap();
                    let seconds = expected.get("seconds").and_then(Json::as_number);
                    let seconds = seconds.and_then(|seconds| seconds.safe_count());
                    assert_eq!(rest.map(|rest| u64::from(rest.count())), seconds, "{name}");
                    let reached = expected.get("reached").and_then(Json::as_bool);
                    assert_eq!(is_over, reached, "{name}");
                }
                "LastTime" => {
                    let last_time =
                        LastTime::new(&asked_movement(asked), &case.held_log().workouts());

                    let expected = case.result().unwrap();
                    let workout = last_time.as_ref().map(|last| last.workout().id().as_str());
                    assert_eq!(workout, Case::text(expected, "sessionId"), "{name}");
                    let sets = last_time.as_ref().map(LastTime::sets).unwrap_or_default().iter();
                    let sets: Vec<&str> = sets.map(|noted| noted.set().id().as_str()).collect();
                    let expected = expected.get("sets").unwrap().as_array().unwrap().iter();
                    let expected: Vec<&str> = expected.map(|id| id.as_str().unwrap()).collect();
                    assert_eq!(sets, expected, "{name}");
                }
                "TrainingLog" => {
                    let log = case.held_log();
                    let expected = case.result().unwrap();
                    let open = log.open().map(|open| open.workout().id().as_str());
                    assert_eq!(open, Case::text(expected, "open"), "{name}");
                }
                // Answered by the receipt.
                "SessionReadout" => continue,
                // How a phone words its numbers, which its screens do.
                "Readout" => continue,
                // The log and the records answer theirs beside their own code. What Coach is told of them stands in the product.
                "TrainingHistory" | "GymVolume" | "GymEstimateScore" | "GymEstimate" => continue,
                "MovementProgress" | "ProgressRecords" | "ProgressCompleteness" => continue,
                "StatsProgress" | "Consistency" | "BodyweightReps" => continue,
                // Answered beside the plan they are over.
                "ReviseWorkoutPlan" | "PlanChanges" => continue,
                other => panic!("{name}: nothing here answers {other}"),
            }
            *answered.entry(case.verb()).or_default() += 1;
        }

        let expected = [
            ("ExpectedLoads", 10),
            ("LastTime", 4),
            ("Prefill", 11),
            ("RestTarget", 9),
            ("TrainingLog", 4),
        ];
        assert_eq!(answered, BTreeMap::from(expected));
    }
}
