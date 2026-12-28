use product_gym::ids::{MovementId, RoutineProposalId, WorkoutProposalId};
use product_gym::plan::SetTarget;
use product_gym::proposal::{Diff, RoutineProposal, Verdict};
use sync_core::json::{Json, ObjectBuilder};

use crate::cases::{Case, CaseFile};
use crate::proposals::board::ProposalCard;
use crate::proposals::decision::{Decision, ProposalName, ProposalStanding};
use crate::proposals::lines::{ChangeKind, ChangedValue, Sides};
use crate::proposals::routine::StandingRoutineProposal;
use crate::proposals::workout::StandingWorkoutProposal;
use crate::records::{DiffLines, GymScope, PlanLines, StoredRecord};

// A change's value in the words the cases were written in, which are not the app's own.
struct English {
    is_pounds: bool,
    is_each: bool,
}

impl English {
    fn load(&self, kg: f64) -> String {
        let (value, unit) = match self.is_pounds {
            true => ((kg / 0.45359237 * 10.0).round() / 10.0, "lb"),
            false => (kg, "kg"),
        };
        let sign = if value < 0.0 { "−" } else { "" };
        let each = if self.is_each { " each" } else { "" };

        format!("{sign}{} {unit}{each}", value.abs())
    }

    fn reps(set: &SetTarget) -> String {
        set.reps().map_or("Max".to_owned(), |reps| reps.count().to_string())
    }

    fn set(&self, set: &SetTarget) -> String {
        let reps = English::reps(set);

        match set.load() {
            Some(load) => format!("{reps} × {}", self.load(load.kg())),
            None if reps == "1" => "1 rep".to_owned(),
            None => format!("{reps} reps"),
        }
    }

    fn target(&self, sets: &[SetTarget]) -> String {
        let Some(first) = sets.first() else {
            return "None".to_owned();
        };
        if sets.iter().any(|set| set != first) {
            let sets: Vec<String> = sets.iter().map(|set| self.set(set)).collect();
            return sets.join(", ");
        }

        let load = first.load().map_or(String::new(), |load| {
            format!(" at {}", self.load(load.kg()))
        });
        format!("{} × {}{load}", sets.len(), English::reps(first))
    }

    fn ordinal(place: usize) -> String {
        let ending = match (place % 100, place % 10) {
            (11..=13, _) => "th",
            (_, 1) => "st",
            (_, 2) => "nd",
            (_, 3) => "rd",
            _ => "th",
        };
        format!("{place}{ending}")
    }

    fn sides<T>(label: &str, sides: &Sides<T>, read: impl Fn(&T) -> String) -> Json {
        let state = match sides {
            Sides::Changed { .. } => "changed",
            Sides::Same(_) => "same",
            Sides::New(_) => "new",
            Sides::Gone(_) => "gone",
        };
        let (before, after) = match sides {
            Sides::Changed { from, to } => (Some(from), Some(to)),
            Sides::Same(value) => (Some(value), Some(value)),
            Sides::New(value) => (None, Some(value)),
            Sides::Gone(value) => (Some(value), None),
        };
        let written =
            |side: Option<&T>| side.map_or(Json::Null, |side| Json::String(read(side).into()));

        ObjectBuilder::new()
            .str("label", label)
            .json("before", written(before))
            .json("after", written(after))
            .str("state", state)
            .object()
    }

    fn value(&self, value: &ChangedValue) -> Json {
        match value {
            ChangedValue::Name(names) => {
                English::sides("Name", names, |name| name.as_str().to_owned())
            }
            ChangedValue::Place(places) => {
                English::sides("Order", places, |place| English::ordinal(place + 1))
            }
            ChangedValue::SetCount(counts) => English::sides("Sets", counts, usize::to_string),
            ChangedValue::Reps(reps) => English::sides("Reps", reps, |reps| {
                English::reps(&SetTarget::new(*reps, None))
            }),
            ChangedValue::Load(loads) => English::sides("Load", loads, |load| {
                load.map_or("Last time".to_owned(), |load| self.load(load.kg()))
            }),
            ChangedValue::Target(sets) => English::sides("Target", sets, |sets| self.target(sets)),
            ChangedValue::Set { number, target } => {
                English::sides(&format!("Set {}", number + 1), target, |set| self.set(set))
            }
            ChangedValue::Rest(rests) => English::sides("Rest", rests, |rest| {
                rest.map_or("Default".to_owned(), |rest| match rest.count() {
                    seconds if seconds >= 120 && seconds % 60 == 0 => {
                        format!("{} min", seconds / 60)
                    }
                    seconds => format!("{seconds} s"),
                })
            }),
        }
    }
}

fn verdict(word: &str) -> Verdict {
    match word.starts_with("Apply") {
        true => Verdict::Apply,
        false => Verdict::Dismiss,
    }
}

fn gone(name: &ProposalName) -> Json {
    let form = format!(
        r#"{{"gone":{{"subject":{{"t":"{}","id":"{}"}},"path":"predicted"}}}}"#,
        name.type_name(),
        name.text()
    );
    Json::parse(form.as_bytes()).unwrap()
}

// A proposal as a case's form shows it. Its record always says where it came from, and most forms leave that out.
fn proposed(case: &Case<'_>) -> RoutineProposal {
    let form = case.asked().get("proposal").unwrap();
    let said = form.get("fields").unwrap().as_object().unwrap();
    let unsaid = [("door", "ask"), ("connection", ""), ("agent", "")];
    let unsaid = unsaid.into_iter().filter(|(field, _)| said.get(field).is_none());

    let fields = said.members().iter().fold(ObjectBuilder::new(), |fields, (field, value)| {
        fields.json(field, value.clone())
    });
    let fields = unsaid.fold(fields, |fields, (field, value)| fields.str(field, value));
    let form = ObjectBuilder::new()
        .json("id", form.get("id").unwrap().clone())
        .json("fields", fields.object())
        .object();
    case.form(
        GymScope::ROUTINE_PROPOSAL,
        &form,
        StoredRecord::routine_proposal,
    )
}

// A proposal and its routine as the cases' forms show them.
fn standing(case: &Case<'_>) -> StandingRoutineProposal {
    let asked = case.asked();
    let routine = |member: &str| {
        let form = asked.get(member).filter(|form| **form != Json::Null)?;
        Some(case.form(GymScope::ROUTINE, form, StoredRecord::routine))
    };

    let stored = routine("routine");
    let is_visible = asked.get("routineVisible").is_none_or(|sight| sight.as_bool().unwrap());
    let is_in_sight = stored.is_some() && is_visible;
    StandingRoutineProposal::new(proposed(case), stored)
        .with_sight(is_in_sight)
        .with_confirmed(routine("confirmedRoutine"))
}

#[test]
fn a_change_to_a_routine_is_shown_and_decided_on_as_the_shared_cases_say() {
    let file = CaseFile::new(include_str!(
        "../../../../../api-contract/gym/domain/proposals-actions.json"
    ));

    let mut answered = 0;
    let mut left_out = Vec::new();
    for case in file.cases() {
        let name = case.name();
        let asked = case.asked();
        let expected = case.expected();

        match case.verb() {
            verb @ ("ApplyProposal" | "DismissProposal") => {
                let id = RoutineProposalId::new(Case::text(asked, "id").unwrap()).unwrap();
                let named = ProposalName::Routine(id.clone());
                let decision = Decision::new(named.clone(), verdict(verb), case.now());
                let proposals = case.routine_proposals();
                let proposal = proposals.into_iter().find(|proposed| *proposed.id() == id);

                let decided = proposal.ok_or_else(|| gone(&named)).and_then(|proposed| {
                    let routine = proposed.routine().clone();
                    let is_in_sight = case.routines("drawn").find(&routine).is_some();
                    let stored = case.routines("stored").find(&routine).cloned();
                    let standing =
                        StandingRoutineProposal::new(proposed, stored).with_sight(is_in_sight);
                    let drafted = standing.draft(&decision, &case.catalogue("stored").unwrap());
                    drafted.map_err(|refused| Case::proposal_refusal(&named, &refused))
                });
                case.assert_decided(decided);
            }
            "StateRefusal" => {
                let standing = standing(&case);
                let named = ProposalName::Routine(standing.proposed().id().clone());
                let said = match asked.get("applying").unwrap().as_bool().unwrap() {
                    true => Verdict::Apply,
                    false => Verdict::Dismiss,
                };
                let decision = Decision::new(named.clone(), said, case.now());
                let drafted = standing.draft(&decision, &case.catalogue("drawn").unwrap());
                let refusal = drafted.err().map(|refused| Case::proposal_refusal(&named, &refused));
                assert_eq!(
                    refusal.unwrap_or(Json::Null),
                    *expected.get("refusal").unwrap(),
                    "{name}"
                );
            }
            "OutOfDate" => {
                let is_outdated =
                    matches!(standing(&case).standing(), ProposalStanding::Outdated(_));
                assert_eq!(
                    Some(is_outdated),
                    expected.get("outOfDate").unwrap().as_bool(),
                    "{name}"
                );
            }
            "ChangeBlocks" => {
                let card = ProposalCard::of_routine(&standing(&case));
                let each = asked.get("each").and_then(Json::as_array).unwrap_or_default();
                let blocks = card.blocks().iter().map(|block| {
                    let movement = block.movement().map(MovementId::as_str);
                    let english = English {
                        is_pounds: Case::text(asked, "units") == Some("lb"),
                        is_each: each.iter().any(|id| id.as_str() == movement),
                    };
                    let kind = match block.kind() {
                        ChangeKind::Renamed => "renamed",
                        ChangeKind::Moved => "moved",
                        ChangeKind::Retargeted => "changed",
                        ChangeKind::Removed => "removed",
                        ChangeKind::Added => "added",
                    };
                    let movement = movement.map_or(Json::Null, |id| Json::String(id.into()));
                    let values = block.values().iter().map(|value| english.value(value));
                    ObjectBuilder::new()
                        .str("kind", kind)
                        .json("exerciseId", movement)
                        .json("fields", Json::Array(values.collect()))
                        .object()
                });
                let told = ObjectBuilder::new()
                    .json("blocks", Json::Array(blocks.collect()))
                    .count("unchanged", card.unchanged() as u64);
                assert_eq!(told.object(), *expected, "{name}");
            }
            "Diff" => {
                let lines = |member: &str| PlanLines::read(asked.get(member).unwrap()).unwrap();
                let changes = Diff::new(&lines("base"), &lines("proposed"));
                assert_eq!(
                    DiffLines::written(&changes),
                    *expected.get("changes").unwrap(),
                    "{name}"
                );
            }
            "ChangeCount" => {
                let base = asked.get("base").unwrap();
                let base = case.form(GymScope::ROUTINE, base, StoredRecord::routine);

                let card = ProposalCard::of_routine(&StandingRoutineProposal::new(
                    proposed(&case),
                    Some(base),
                ));
                let count = expected.get("changeCount").and_then(Json::as_number).unwrap();
                assert_eq!(
                    card.change_count().map(u64::from),
                    count.safe_count(),
                    "{name}"
                );
            }
            // Coach's to make, and its own test answers them.
            "ProposeRoutine" => continue,
            // How the iPhone checks a record's own fields. This phone reads them through one reader, which the abilities' cases hold.
            verb @ ("Metadata" | "RoutineCreation" | "ValidateProposal") => {
                left_out.push(verb);
                continue;
            }
            other => panic!("{name}: nothing here answers {other}"),
        }
        answered += 1;
    }

    assert_eq!((answered, left_out.len()), (99, 8));
}

#[test]
fn a_change_to_a_workout_s_plan_is_shown_and_decided_on_as_the_shared_cases_say() {
    let file = CaseFile::new(include_str!(
        "../../../../../api-contract/gym/domain/workout-proposals-actions.json"
    ));

    let mut answered = 0;
    for case in file.cases() {
        let name = case.name();
        if case.verb() == "ProposeWorkout" {
            continue;
        }

        let id = WorkoutProposalId::new(Case::text(case.asked(), "id").unwrap()).unwrap();
        let named = ProposalName::Workout(id.clone());
        let proposals = case.workout_proposals();
        let proposal = proposals.into_iter().find(|proposed| *proposed.id() == id);
        let log = case.held_log();
        let standing = proposal.map(|proposed| {
            let workout = proposed.workout().clone();
            let stored = log.stored().find(&workout);
            let stored = stored.map(|held| log.stored().logged(held.workout()));
            let is_in_sight = log.drawn().find(&workout).is_some();
            StandingWorkoutProposal::new(proposed, stored, is_in_sight, case.now())
        });

        match case.verb() {
            verb @ ("ApplyWorkoutProposal" | "DismissWorkoutProposal") => {
                let decision = Decision::new(named.clone(), verdict(verb), case.now());
                let decided = standing.ok_or_else(|| gone(&named)).and_then(|standing| {
                    let drafted = standing.draft(&decision, &case.catalogue("stored").unwrap());
                    drafted.map_err(|refused| Case::proposal_refusal(&named, &refused))
                });
                case.assert_decided(decided);
            }
            "WorkoutOutOfDate" => {
                let card = ProposalCard::of_workout(&standing.unwrap());
                let outdated = match card.standing() {
                    ProposalStanding::Outdated(reason) => {
                        let told = ObjectBuilder::new().str("reason", reason.name());
                        match card.logged_since() {
                            Some(movement) => told.str("exerciseId", movement.as_str()).object(),
                            None => told.object(),
                        }
                    }
                    ProposalStanding::Waiting | ProposalStanding::Decided(_) => Json::Null,
                };
                assert_eq!(
                    outdated,
                    *case.result().unwrap().get("outOfDate").unwrap(),
                    "{name}"
                );
            }
            other => panic!("{name}: nothing here answers {other}"),
        }
        answered += 1;
    }

    assert_eq!(answered, 38);
}
