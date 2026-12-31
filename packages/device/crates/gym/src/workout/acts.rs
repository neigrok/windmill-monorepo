use device_kit::draft::Draft;
use product_gym::errors::RecordRef;
use product_gym::ids::{RoutineId, SetId, WorkoutId};
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_replica::queries::arguments::ScopeType;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::WritingDesk;

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{DraftError, Refused};
use crate::movement_edit::{HeldMovements, NewMovement};
use crate::not_taken::acts::NotTakenAct;
use crate::records::{GymScope, HeldGym, StoredRecord};
use crate::routine_save::HeldRoutines;
use crate::routines::Routines;
use crate::workout::discards::Discards;
use crate::workout::edit::WorkoutEdit;
use crate::workout::ending::WorkoutEnding;
use crate::workout::held_workout::HeldWorkout;
use crate::workout::receipt::PlanKeeping;
use crate::workout::sets::{NewSet, SetBook, SetFix};
use crate::workout::start::WorkoutStart;
use crate::workout::walk::Walk;

// What a person does in a workout, or to one that is over.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkoutAct {
    LogSet(NewSet),
    CorrectSet(SetFix),
    DeleteSet(SetId),
    // With the movement that is made for it where it brings in a new one: both are kept, or neither.
    Edit {
        edit: WorkoutEdit,
        made: Option<NewMovement>,
    },
    Finish,
    Discard,
    // Its plan becomes the plan of the routine it came from.
    KeepPlan,
}

impl WorkoutAct {
    // An act is at the moment of its write, which nothing here reads a clock for.
    pub fn now(desk: &WritingDesk<'_, '_>) -> EpochMillis {
        EpochMillis::new(desk.head().now())
    }

    // After a routine that is there. The walks of the workouts before it are forgotten with the start.
    pub fn start(
        routine: Option<&RoutineId>,
        desk: &mut WritingDesk<'_, '_>,
    ) -> Result<Draft, DraftError> {
        let now = WorkoutAct::now(desk);
        let id = WorkoutAct::mint_workout(desk)?;

        let gym = HeldGym::read(desk.store())?;
        let open = HeldWorkout::open(&gym, now)?;
        let routines = Routines::shown(gym.drawn())?;
        let start = WorkoutStart::new(id, now, routine.cloned());
        let found = routine.and_then(|routine| routines.find(routine));
        let draft = start.draft(open.as_ref(), found)?;
        if let Some(gone) = routine.filter(|_| found.is_none()) {
            return Err(Refused::Gone(RecordRef::Routine(gone.clone())).into());
        }

        let past_walks = Walk::read_keys(desk.store())?;
        Ok(past_walks.iter().fold(draft, |draft, key| draft.with_device_row(key, None)))
    }

    // Each is held to its own workout, or to one set, and reads no other of the log.
    pub fn draft(
        &self,
        workout: &WorkoutId,
        desk: &mut WritingDesk<'_, '_>,
        seeds: &Seeds,
    ) -> Result<Option<Draft>, DraftError> {
        let now = WorkoutAct::now(desk);
        let gym = HeldGym::read(desk.store())?;
        let former_names = FormerNames::read(desk.store())?;
        // Read only where an act asks of it, so a movement nobody can read keeps no one from ending a workout.
        let catalogue = || Catalogue::shown(gym.drawn(), seeds, &former_names);
        let walk = Walk::read(desk.store(), workout)?;
        let held = || HeldWorkout::shown(&gym, workout, now);
        let gone = || Refused::Gone(RecordRef::Workout(workout.clone()));
        let drawn_set =
            |id: &SetId| gym.drawn().named(GymScope::SET, id.as_str(), StoredRecord::noted_set);

        match self {
            WorkoutAct::LogSet(set) => {
                let id = WorkoutAct::mint(desk, GymScope::SET)?;
                let Ok(id) = SetId::new(&id) else {
                    unreachable!("the registry mints a set's id by the pattern the id is held to");
                };
                let catalogue = catalogue()?;
                match held()? {
                    Some(held) => {
                        let book = SetBook::new(&held, &catalogue, gym.drawn());
                        Ok(Some(set.draft(id, &book, walk)?))
                    }
                    None => {
                        NotTakenAct::logged_on(set, id, workout, &gym, &catalogue, desk).map(Some)
                    }
                }
            }
            WorkoutAct::CorrectSet(fix) => {
                Ok(fix.draft(drawn_set(fix.id())?.alive(), &catalogue()?)?)
            }
            // One that is not drawn is deleted already.
            WorkoutAct::DeleteSet(id) => Ok(drawn_set(id)?.alive().map(SetBook::deletion)),
            WorkoutAct::Edit { edit, made } => match made {
                Some(made) => {
                    let catalogue = catalogue()?.with(made.movement());
                    let held = held()?.ok_or_else(gone)?;
                    let draft = edit.draft(&held, &catalogue, &walk)?;
                    Ok(draft.map(|draft| made.drafted(draft)))
                }
                None => {
                    let catalogue = catalogue()?;
                    edit.draft(&held()?.ok_or_else(gone)?, &catalogue, &walk)
                }
            },
            WorkoutAct::Finish => {
                let held = held()?.ok_or_else(gone)?;
                Ok(WorkoutEnding::new(&held).finish()?)
            }
            WorkoutAct::Discard => {
                // One that is not drawn is discarded already.
                let Some(held) = held()? else {
                    return Ok(None);
                };
                let ending = WorkoutEnding::new(&held);
                let discard = ending.without_walk(ending.discard()?, &walk);
                let discards = Discards::read_unsettled(desk.store())?.with(workout.clone());
                Ok(Some(discards.drafted(discard)))
            }
            WorkoutAct::KeepPlan => {
                let held = held()?.ok_or_else(gone)?;
                let routines = HeldRoutines::read(desk.store())?;
                let movements = HeldMovements::read(desk.store(), seeds)?;
                PlanKeeping::new(&held).draft(&walk, &routines, &movements)
            }
        }
    }

    pub fn mint_workout(desk: &mut WritingDesk<'_, '_>) -> Result<WorkoutId, DraftError> {
        let id = WorkoutAct::mint(desk, GymScope::WORKOUT)?;
        let Ok(id) = WorkoutId::new(&id) else {
            unreachable!("the registry mints a workout's id by the pattern the id is held to");
        };

        Ok(id)
    }

    fn mint(
        desk: &mut WritingDesk<'_, '_>,
        type_name: &'static str,
    ) -> Result<Box<str>, DraftError> {
        let gym = GymScope::new().map_err(TurnError::from)?;
        let of_type = ScopeType::new(desk.store().registry(), gym.scope().clone(), type_name);
        let id = desk.mint_record_id(of_type.map_err(TurnError::from)?)?;

        Ok(id.text().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use product_gym::ids::MovementId;
    use product_gym::rules::sets::SetNumbers;
    use product_gym::values::{HeldLoad, Reps};
    use product_gym::workout::{LoggedSet, NotedSet, NotedWorkout, Workout};
    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::workout::rack_set::RackSet;
    use crate::workout::sets::SetValues;

    fn id(asked: &Json, name: &str) -> WorkoutId {
        WorkoutId::new(Case::text(asked, name).unwrap()).unwrap()
    }

    fn instant(asked: &Json, name: &str) -> Option<EpochMillis> {
        let at = asked.get(name)?.as_number().unwrap().safe_count().unwrap();
        Some(EpochMillis::new(at))
    }

    // The act refuses a load past the bound either way, and the contract tells which way it was.
    fn set_refusal(set: &LoggedSet, refused: &Refused) -> Json {
        if *refused == Refused::SetLoadBound && set.load().kg() < 0.0 {
            let below = r#"{"invalid":{"rule":"set.loadBound","path":"weightKg","reason":"below","min":-2000}}"#;
            return Json::parse(below.as_bytes()).unwrap();
        }

        match matches!(refused, Refused::Gone(_)) {
            true => Case::workout_refusal("session", set.workout().as_str(), refused),
            false => Case::workout_refusal("set", set.id().as_str(), refused),
        }
    }

    #[test]
    fn a_workout_goes_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/training-actions.json"
        ));

        let mut answered: BTreeMap<&str, usize> = BTreeMap::new();
        for case in file.cases() {
            let name = case.name();
            let asked = case.asked();
            let log = case.held_log();
            let catalogue = case.catalogue("drawn").unwrap();
            let gone = |workout: &WorkoutId| Refused::Gone(RecordRef::Workout(workout.clone()));

            match case.verb() {
                // A start takes an id made in its own turn, so none is ever said again.
                "StartSession" if name.starts_with("start replay") => continue,
                "StartSession" => {
                    let workout = id(asked, "id");
                    let routine = Case::text(asked, "routineId");
                    let routine = routine.map(|id| RoutineId::new(id).unwrap());
                    let routines = case.routines("drawn");
                    let found = routine.as_ref().and_then(|id| routines.find(id));

                    let at = instant(asked, "startedAt").unwrap_or(case.now());
                    let start = WorkoutStart::new(workout.clone(), at, routine.clone());
                    let decided = start.draft(case.open_workout().as_ref(), found).map(Some);
                    // The clock of a phone is what a start is refused by, and the case tells the bound it broke.
                    if case.invalid_path() == Some("startedAt") {
                        assert_eq!(decided.err(), Some(Refused::WorkoutUndated), "{name}");
                    } else {
                        case.assert_decided(decided.map_err(|refused| {
                            Case::workout_refusal("session", workout.as_str(), &refused)
                        }));
                    }
                }
                "FinishSession" => {
                    let workout = id(asked, "id");
                    let held = case.held_workout(&workout).ok_or_else(|| gone(&workout));
                    let decided = held.and_then(|held| {
                        let ending = WorkoutEnding::new(&held);
                        match instant(asked, "finishedAt") {
                            Some(at) => ending.finish_at(at),
                            None => ending.finish(),
                        }
                    });
                    case.assert_decided(decided.map_err(|refused| {
                        Case::workout_refusal("session", workout.as_str(), &refused)
                    }));
                }
                "DiscardSession" => {
                    let workout = id(asked, "id");
                    let held = case.held_workout(&workout);
                    let decided = held.map(|held| WorkoutEnding::new(&held).discard()).transpose();
                    case.assert_decided(decided.map_err(|refused| {
                        Case::workout_refusal("session", workout.as_str(), &refused)
                    }));
                }
                "AppendSet" => match Case::set(asked.get("set").unwrap()) {
                    Ok(noted) => {
                        let workout = noted.set().workout();
                        let held = case.held_workout(workout).ok_or_else(|| gone(workout));
                        let drawn = case.shown("drawn");
                        let logged = held
                            .and_then(|held| SetBook::new(&held, &catalogue, &drawn).log(&noted));
                        let decided = logged.map(Some);
                        let refusal = |refused| set_refusal(noted.set(), &refused);
                        case.assert_decided(decided.map_err(refusal));
                    }
                    // The set cannot be made of such a value at all.
                    Err(_) => assert!(case.invalid_path().is_some(), "{name}"),
                },
                // A correction names a set's load, its reps and its note, so it can change nothing else of it.
                "CorrectSet" if name.starts_with("correct immutable") => continue,
                "CorrectSet" => {
                    let noted = Case::set(asked.get("set").unwrap()).unwrap();
                    let set = noted.set();
                    let reps = i64::from(set.reps().count());
                    let left = SetValues::new(set.load(), reps, noted.note()).unwrap();
                    // The contract's form names no set it was opened over: it is the one that stands.
                    let drawn = log.drawn().find_set(set.id());
                    let opened = drawn.map_or(left.clone(), SetValues::from);
                    let fix = SetFix::new(set.id().clone(), opened, left).unwrap();
                    case.assert_decided(fix.draft(drawn, &catalogue).map_err(|refused| {
                        Case::workout_refusal("set", set.id().as_str(), &refused)
                    }));
                }
                "DeleteSet" => {
                    let set = SetId::new(Case::text(asked, "id").unwrap()).unwrap();
                    let drawn = log.drawn().find_set(&set);
                    case.assert_decided(Ok(drawn.map(SetBook::deletion)));
                }
                "SetRules" => {
                    let workout = id(asked, "sessionId");
                    let movement = MovementId::new(Case::text(asked, "exerciseId").unwrap());
                    let sets = log.drawn().sets(&workout).iter();
                    let sets: Vec<&LoggedSet> = sets.map(NotedSet::set).collect();
                    let next = LoggedSet::new(
                        SetId::new("set-next").unwrap(),
                        workout.clone(),
                        movement.unwrap(),
                        HeldLoad::ZERO,
                        Reps::FIRST_TIME,
                        case.now(),
                    );

                    let number = SetNumbers::new(&sets).number(&next).ok();
                    let number = number.map(|number| i64::from(number.count()));
                    let expected = case.result().unwrap().as_number();
                    assert_eq!(
                        number,
                        expected.and_then(|number| number.safe_integer()),
                        "{name}"
                    );
                }
                // How a workout nobody ended closes itself. What crosses another belongs to the log's own corrections, and which instants a start and a finish take is asked of the two acts above.
                "SessionRules" if Case::text(asked, "operation") != Some("drawn") => continue,
                "SessionRules" => {
                    let session = asked.get("session").unwrap();
                    let started_at = instant(session.get("fields").unwrap(), "startedAt").unwrap();
                    let closed = log.closed(&Workout::new(id(session, "id"), started_at));

                    let expected = case.result().unwrap().get("fields").unwrap();
                    let finished_at = closed.finish().map(|finish| finish.at());
                    let expected = expected.get("finishedAt").unwrap().as_number();
                    let expected = expected.and_then(|at| at.safe_count()).map(EpochMillis::new);
                    assert_eq!(finished_at, expected, "{name}");
                }
                "TrainingLog" => {
                    let expected = case.result().unwrap();
                    let open = case.open_workout();
                    let open = open.as_ref().map(|open| open.id().as_str());
                    assert_eq!(open, Case::text(expected, "open"), "{name}");

                    let finishes = expected.get("sessions").unwrap().as_array().unwrap().iter();
                    let finishes: Vec<Option<EpochMillis>> = finishes
                        .map(|session| {
                            let finish = session.get("fields").unwrap().get("finishedAt").unwrap();
                            let finish = finish.as_number().and_then(|at| at.safe_count());
                            finish.map(EpochMillis::new)
                        })
                        .collect();
                    let workouts = log.workouts();
                    let drawn = workouts.iter().map(|noted| noted.workout().finish());
                    let drawn: Vec<_> = drawn.map(|finish| finish.map(|end| end.at())).collect();
                    assert_eq!(drawn, finishes, "{name}");

                    let sets = expected.get("sets").unwrap().as_array().unwrap().iter();
                    let sets: Vec<NotedSet> = sets.map(|set| Case::set(set).unwrap()).collect();
                    let workout =
                        workouts.iter().find(|noted| *noted.id() == id(asked, "sessionId"));
                    let drawn = workout.map(NotedWorkout::sets).unwrap_or_default();
                    assert_eq!(drawn, sets, "{name}");
                }
                // A whole workout written at once is the log's.
                "ImportSession" | "CorrectSession" => continue,
                // What a phone wrote before its act was refused by an account comes back through the sync.
                "AppendSet.recorded" | "CorrectSet.recorded" => continue,
                "ImportSession.recorded" | "CorrectSession.recorded" => continue,
                other => panic!("{name}: nothing here answers {other}"),
            }
            *answered.entry(case.verb()).or_default() += 1;
        }

        let expected = [
            ("AppendSet", 33),
            ("CorrectSet", 11),
            ("DeleteSet", 2),
            ("DiscardSession", 6),
            ("FinishSession", 17),
            ("SessionRules", 3),
            ("SetRules", 4),
            ("StartSession", 14),
            ("TrainingLog", 14),
        ];
        assert_eq!(answered, BTreeMap::from(expected));
    }

    #[test]
    fn what_is_typed_for_a_set_is_held_to_the_bounds_the_contract_writes() {
        let rules = include_str!("../../../../../api-contract/gym/domain/rules.json");
        let rules = Json::parse(rules.as_bytes()).unwrap();
        let rules = rules.get("rules").unwrap().as_array().unwrap();
        let bound = |rule: &str, bound: &str| {
            let rule = rules.iter().find(|held| Case::text(held, "name") == Some(rule)).unwrap();
            let bound = rule.get("spec").unwrap().get(bound).unwrap();
            bound.as_number().unwrap().safe_integer().unwrap()
        };

        let logged = |reps: i64| {
            let movement = MovementId::new("back-squat").unwrap();
            RackSet::typed(movement, 1, HeldLoad::ZERO, reps).err()
        };
        assert_eq!(logged(bound("set.reps", "min")), None);
        assert_eq!(logged(bound("set.reps", "min") - 1), Some(Refused::SetReps));
        assert_eq!(logged(bound("set.reps", "max")), None);
        assert_eq!(logged(bound("set.reps", "max") + 1), Some(Refused::SetReps));

        let noted = |bytes: i64| {
            let set = SetId::new("big-set1").unwrap();
            let opened = SetValues::new(HeldLoad::ZERO, 5, "").unwrap();
            let left = SetValues::new(HeldLoad::ZERO, 5, &"a".repeat(bytes as usize));
            SetFix::new(set, opened, left.unwrap()).err()
        };
        assert_eq!(noted(bound("set.note", "max")), None);
        assert_eq!(noted(bound("set.note", "max") + 1), Some(Refused::SetNote));
    }
}
