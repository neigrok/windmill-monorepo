use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::ids::MovementId;
use product_gym::plan::Plan;
use product_gym::plan_edit::{PlanEdit, PlanRevision};
use sync_core::id::RecordId;

use crate::catalogue::Catalogue;
use crate::errors::{DraftError, ReadError, Refused};
use crate::records::{GymScope, PlanLines};
use crate::workout::held_workout::HeldWorkout;

// What a person changes in the plan of a workout, over the plan they saw.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanChange {
    seen: Option<Plan>,
    edits: Vec<PlanEdit>,
}

impl PlanChange {
    pub fn new(seen: Option<Plan>, edits: Vec<PlanEdit>) -> PlanChange {
        PlanChange { seen, edits }
    }

    // The whole plan under a guard, or none where the edits leave it as it stands.
    pub fn draft(
        &self,
        workout: &HeldWorkout,
        catalogue: &Catalogue,
    ) -> Result<Option<Draft>, DraftError> {
        PlanChange::refuse_closed(workout)?;

        let Some(plan) = workout.standing().plan().map_err(ReadError::from)? else {
            return Err(Refused::PlanAbsent.into());
        };
        if self.seen.as_ref() != Some(plan) {
            return Err(Refused::Stale(RecordRef::Workout(workout.id().clone())).into());
        }

        let lifted: BTreeSet<MovementId> =
            workout.sets().map(|set| set.movement().clone()).collect();
        let revision = PlanRevision::new(plan, &lifted, catalogue.movements());
        let revised = revision.run(&self.edits).map_err(Refused::PlanEdit)?;
        if revised == *plan {
            return Ok(None);
        }

        let id = RecordId::named(workout.id().as_str());
        let update = RecordWrite::update(GymScope::WORKOUT, id.clone())
            .with_value("plan", PlanLines::written_plan(&revised));
        Ok(Some(
            Draft::new().guarding(GymScope::WORKOUT, &id, &["plan"]).with(update),
        ))
    }

    pub fn refuse_closed(workout: &HeldWorkout) -> Result<(), Refused> {
        match workout.logged().is_closed(workout.now()) {
            true => Err(Refused::WorkoutFinished(workout.id().clone())),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use product_gym::ids::WorkoutId;
    use product_gym::proposal::Diff;
    use product_gym::reads::plan_changes::{PlanChanges, PlanOffer};
    use product_gym::values::RestSeconds;
    use sync_core::json::Json;

    use super::*;
    use crate::cases::{Case, CaseFile};
    use crate::workout::log::StoredWorkout;

    // None where a value of it is one that no plan of this build can hold.
    fn edit(operation: &Json) -> Option<PlanEdit> {
        let count = |name: &str| {
            let count = operation.get(name).unwrap().as_number().unwrap();
            count.safe_count().unwrap() as usize
        };
        let movement = || MovementId::new(Case::text(operation, "exerciseId").unwrap()).unwrap();

        Some(match Case::text(operation, "op").unwrap() {
            "retarget" => {
                let target = Json::Array(Box::new([operation.get("target").unwrap().clone()]));
                PlanEdit::Retarget {
                    line: count("index"),
                    set: count("set"),
                    target: *PlanLines::sets(&target)?.first()?,
                }
            }
            "add_set" => PlanEdit::AddSet {
                line: count("index"),
            },
            "remove_set" => PlanEdit::RemoveSet {
                line: count("index"),
                set: count("set"),
            },
            "swap" => PlanEdit::Swap {
                line: count("index"),
                movement: movement(),
            },
            "add_movement" => PlanEdit::AddMovement(movement()),
            "remove_movement" => PlanEdit::RemoveMovement {
                line: count("index"),
            },
            "set_rest" => PlanEdit::SetRest {
                line: count("index"),
                rest: match operation.get("restSeconds").unwrap().as_number() {
                    Some(rest) => Some(RestSeconds::new(rest.safe_integer().unwrap()).ok()?),
                    None => None,
                },
            },
            other => panic!("no edit goes by {other}"),
        })
    }

    #[test]
    fn a_plan_is_revised_and_compared_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../../api-contract/gym/domain/workout-plan-actions.json"
        ));

        let mut revised = 0;
        let mut compared = 0;
        let mut prefilled = 0;
        for case in file.cases() {
            let name = case.name();
            let asked = case.asked();
            let catalogue = case.catalogue("drawn").unwrap();

            match case.verb() {
                // A plan of this build holds no target of zero reps, stored or not, and no server takes one.
                "ReviseWorkoutPlan" if name.contains("out of today's bounds") => continue,
                "ReviseWorkoutPlan" => {
                    revised += 1;
                    let id = WorkoutId::new(Case::text(asked, "sessionId").unwrap()).unwrap();
                    let operations = asked.get("operations").unwrap().as_array().unwrap();
                    let edits: Option<Vec<PlanEdit>> = operations.iter().map(edit).collect();
                    let Some(edits) = edits else {
                        let is_value =
                            |path: &str| path.ends_with(".reps") || path.ends_with(".restSeconds");
                        assert!(case.invalid_path().is_some_and(is_value), "{name}");
                        continue;
                    };

                    let seen = asked.get("base").and_then(PlanLines::plan);
                    let change = PlanChange::new(seen, edits);
                    let decided = match case.held_workout(&id) {
                        Some(held) => change.draft(&held, &catalogue),
                        None => Err(Refused::Gone(RecordRef::Workout(id.clone())).into()),
                    };
                    let decided = decided.map_err(|error| match error {
                        DraftError::Refused(refused) => {
                            Case::workout_refusal("session", id.as_str(), &refused)
                        }
                        DraftError::Read(error) => panic!("{name}: {error:?}"),
                    });
                    case.assert_decided(decided);
                }
                "PlanChanges" => {
                    compared += 1;
                    let id = WorkoutId::new(Case::text(asked, "sessionId").unwrap()).unwrap();
                    let log = case.log("drawn");
                    let held = log.find(&id).unwrap();
                    let routines = case.routines("drawn");
                    let routine = held.workout().routine().and_then(|id| routines.find(id));
                    let started_from = StoredWorkout::started_from(held);
                    let changes = PlanChanges::new(held.workout(), None, routine, started_from);

                    let expected = case.result().unwrap();
                    let lines = |diff: &Diff| -> Vec<(String, String)> {
                        let lines = diff.lines().iter();
                        lines
                            .map(|line| {
                                let movement = line.movement().as_str().to_owned();
                                (line.change().name().to_owned(), movement)
                            })
                            .collect()
                    };
                    let expected_lines = expected.get("changes").unwrap().as_array().unwrap();
                    let expected_lines: Vec<(String, String)> = expected_lines
                        .iter()
                        .map(|line| {
                            let kind = Case::text(line, "kind").unwrap().to_owned();
                            (kind, Case::text(line, "exerciseId").unwrap().to_owned())
                        })
                        .collect();
                    let shown = changes.as_ref().map(|changes| lines(changes.diff()));
                    assert_eq!(shown.unwrap_or_default(), expected_lines, "{name}");

                    let count = changes.as_ref().map_or(0, PlanChanges::change_count);
                    let expected_count = expected.get("changeCount").unwrap().as_number().unwrap();
                    assert_eq!(
                        Some(u64::from(count)),
                        expected_count.safe_count(),
                        "{name}"
                    );
                    let offer = match changes.map_or(PlanOffer::Nothing, |changes| changes.offer())
                    {
                        PlanOffer::Save => "save",
                        PlanOffer::RoutineChanged => "routineChanged",
                        PlanOffer::Nothing => "none",
                    };
                    assert_eq!(Some(offer), Case::text(expected, "offer"), "{name}");
                }
                // Answered beside the other reads of a movement, with the open workout.
                "Prefill" => prefilled += 1,
                // What Coach is told of a workout.
                "TrainingHistory" => continue,
                other => panic!("{name}: nothing here answers {other}"),
            }
        }

        assert_eq!((revised, compared, prefilled), (53, 11, 4));
    }
}
