use std::collections::BTreeMap;

use crate::changes::{Change, Changes};
use crate::errors::Refusal;
use crate::ids::{MovementId, WorkoutId};
use crate::intent::Maker;
use crate::movement::Movements;
use crate::values::SetNumber;
use crate::workout::{LoggedSet, Workout};

// The highest number taken in each workout for each movement: by the sets stored, then by the ones an intent logs.
#[derive(Debug, Default)]
pub struct SetNumbers(BTreeMap<WorkoutId, BTreeMap<MovementId, SetNumber>>);

impl SetNumbers {
    pub fn new(sets: &[&LoggedSet]) -> SetNumbers {
        let mut numbers = SetNumbers::default();
        for set in sets {
            if let Some(number) = set.number() {
                numbers.take(set, number);
            }
        }
        numbers
    }

    // The number a new set takes: the one a correction gave it, else the next.
    pub fn number(&self, set: &LoggedSet) -> Result<SetNumber, Refusal> {
        if let Some(number) = set.number() {
            return Ok(number);
        }

        let highest = self.0.get(set.workout()).and_then(|taken| taken.get(set.movement()));
        SetNumber::after(highest.copied()).map_err(Refusal::SetNumberSpent)
    }

    // The set as it lands, whose number the next one of its movement counts from.
    pub fn numbered(&mut self, set: &LoggedSet) -> Result<LoggedSet, Refusal> {
        let number = self.number(set)?;

        self.take(set, number);
        Ok(set.clone().with_number(number))
    }

    pub fn take(&mut self, set: &LoggedSet, number: SetNumber) {
        self.0
            .entry(set.workout().clone())
            .or_default()
            .entry(set.movement().clone())
            .and_modify(|highest| *highest = number.max(*highest))
            .or_insert(number);
    }
}

// A workout the account does not hold is the engine's to refuse, as the set's parent.
pub fn log_set(
    set: &LoggedSet,
    maker: Maker,
    workout: Option<&Workout>,
    movements: &Movements,
) -> Result<Changes, Refusal> {
    set.load().entered().map_err(Refusal::LoadBound)?;

    // A late set of a workout the server closed as stale takes the finish with it.
    let logged_late = match maker {
        Maker::Delta => workout,
        Maker::Command | Maker::DeltaAndCommand => None,
    };
    let mut changes = Changes::default();
    if let Some(workout) = logged_late {
        if !workout.continues(set.completed_at()) {
            return Err(Refusal::WorkoutFinished(workout.id().clone()));
        }
        if workout.finish().is_some_and(|finish| set.completed_at() > finish.at()) {
            changes.add(Change::WorkoutContinued {
                workout: workout.id().clone(),
                until: set.completed_at(),
            });
        }
    }

    if movements.find(set.movement()).is_none() {
        return Err(Refusal::UnknownMovement(set.movement().clone()));
    }
    Ok(changes)
}

// A set an agent enters, which the app's own controls would have kept to its movement's floor.
pub fn refuse_entered_set(set: &LoggedSet, movements: &Movements) -> Result<(), Refusal> {
    let load = set.load().entered().map_err(Refusal::LoadBound)?;
    let Some(movement) = movements.find(set.movement()) else {
        return Err(Refusal::UnknownMovement(set.movement().clone()));
    };

    if load.is_assisted() && !movement.takes_assistance() {
        return Err(Refusal::LoadFloor(set.movement().clone()));
    }
    Ok(())
}

// A stored set's instant is changed by a correction alone, which checks it against the workout's own.
pub fn correct_set(
    stored: &LoggedSet,
    joined: Option<&LoggedSet>,
    is_redated: bool,
) -> Result<(), Refusal> {
    if let Some(joined) = joined.filter(|joined| joined.load() != stored.load()) {
        joined.load().entered().map_err(Refusal::LoadBound)?;
    }
    if is_redated {
        return Err(Refusal::SetRedated(stored.id().clone()));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::SetId;
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::time::EpochMillis;
    use crate::values::{HeldLoad, Name, Reps};
    use crate::workout::{ClosedBy, Finish};

    fn seeds() -> Seeds {
        Seeds::new(vec![SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )])
    }

    fn set(id: &str, movement: &str, kg: f64, completed_at: EpochMillis) -> LoggedSet {
        LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            MovementId::new(movement).unwrap(),
            HeldLoad::new(kg).unwrap(),
            Reps::new(5).unwrap(),
            completed_at,
        )
    }

    fn workout(finish: Option<Finish>) -> Workout {
        let id = WorkoutId::new("workout-1").unwrap();
        let open = Workout::new(id, EpochMillis::new(1_800_000_000_000));
        match finish {
            Some(finish) => open.with_finish(finish),
            None => open,
        }
    }

    #[test]
    fn a_late_set_moves_a_stale_close_within_four_hours_of_it() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let closed_at = EpochMillis::new(1_800_003_600_000);
        let stale = workout(Some(Finish::new(closed_at, Some(ClosedBy::Stale))));
        let logged = |completed_at: EpochMillis| {
            let late = set("set-late", "squat", 100.0, completed_at);
            log_set(&late, Maker::Delta, Some(&stale), &movements)
        };

        let last_allowed = closed_at.after(Workout::STALE_AFTER);
        assert_eq!(
            logged(last_allowed),
            Ok(Changes::new(vec![Change::WorkoutContinued {
                workout: WorkoutId::new("workout-1").unwrap(),
                until: last_allowed,
            }]))
        );
        assert_eq!(logged(closed_at), Ok(Changes::default()));

        let refusal = logged(EpochMillis::new(last_allowed.millis() + 1)).unwrap_err();
        assert_eq!(refusal.code(), "session-finished");
        assert_eq!(refusal.to_string(), "workout workout-1 is over");
    }

    #[test]
    fn a_workout_its_lifter_finished_takes_a_set_from_a_command_alone() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let finished_at = EpochMillis::new(1_800_003_600_000);
        let finished = workout(Some(Finish::new(finished_at, Some(ClosedBy::Finish))));
        let forgotten = set(
            "set-0001",
            "squat",
            100.0,
            EpochMillis::new(1_800_001_000_000),
        );
        let logged = |maker: Maker| log_set(&forgotten, maker, Some(&finished), &movements);

        assert_eq!(logged(Maker::Command), Ok(Changes::default()));
        assert_eq!(logged(Maker::DeltaAndCommand), Ok(Changes::default()));
        assert_eq!(
            logged(Maker::Delta),
            Err(Refusal::WorkoutFinished(
                WorkoutId::new("workout-1").unwrap()
            ))
        );
    }

    #[test]
    fn a_set_is_of_a_known_movement_under_a_load_within_the_bound() {
        let seeds = seeds();
        let movements = Movements::new(&seeds, vec![], vec![]);
        let open = workout(None);
        let logged = |movement: &str, kg: f64| {
            let new = set(
                "set-0001",
                movement,
                kg,
                EpochMillis::new(1_800_000_060_000),
            );
            log_set(&new, Maker::Delta, Some(&open), &movements)
        };

        assert_eq!(logged("squat", -2_000.0), Ok(Changes::default()));

        let refusals = [
            logged("squat", 2_000.01).unwrap_err(),
            logged("unheard-of", 100.0).unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            ["invalid", "unknown-exercise"]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "a load lies within 2000 kg either way, and this one does not",
                "the account has no movement unheard-of",
            ]
        );
    }

    #[test]
    fn a_stored_set_keeps_an_old_load_and_its_instant() {
        let at = EpochMillis::new(1_800_000_060_000);
        let stored = set("set-0001", "squat", 2_500.0, at);
        let noted = stored.clone().with_note("Easy".to_owned());
        let reloaded = set("set-0001", "squat", 2_600.0, at);

        assert_eq!(correct_set(&stored, Some(&noted), false), Ok(()));
        assert_eq!(correct_set(&stored, None, false), Ok(()));

        let refusals = [
            correct_set(&stored, Some(&reloaded), false).unwrap_err(),
            correct_set(&stored, Some(&noted), true).unwrap_err(),
            correct_set(&stored, None, true).unwrap_err(),
        ];
        assert_eq!(refusals.each_ref().map(Refusal::code), ["invalid"; 3]);
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "a load lies within 2000 kg either way, and this one does not",
                "the instant of set set-0001 is changed by a correction",
                "the instant of set set-0001 is changed by a correction",
            ]
        );
    }

    #[test]
    fn a_set_takes_the_number_after_the_highest_of_its_movement_and_none_past_the_last() {
        let at = EpochMillis::new(1_800_000_060_000);
        let number = |count: i64| SetNumber::new(count).unwrap();
        let stored = [
            set("set-0001", "squat", 100.0, at).with_number(number(3)),
            set("set-0002", "squat", 100.0, at).with_number(number(1)),
            set("set-0003", "press", 50.0, at).with_number(number(i64::from(u32::MAX >> 1))),
        ];
        let mut numbers = SetNumbers::new(&stored.each_ref());

        let next = set("set-0004", "squat", 100.0, at);
        assert_eq!(numbers.number(&next), Ok(number(4)));

        numbers.take(&next, number(4));
        assert_eq!(
            numbers.number(&set("set-0005", "squat", 100.0, at)),
            Ok(number(5))
        );
        assert_eq!(
            numbers.number(&set("set-0006", "dip", 0.0, at)),
            Ok(number(1))
        );
        assert_eq!(numbers.number(&next.with_number(number(2))), Ok(number(2)));

        let refusal = numbers.number(&set("set-0007", "press", 50.0, at)).unwrap_err();
        assert_eq!(refusal.code(), "invalid");
        assert_eq!(
            refusal.to_string(),
            "a set's number must be a whole number from 1 to 2147483647, and this one is not"
        );
    }
}
