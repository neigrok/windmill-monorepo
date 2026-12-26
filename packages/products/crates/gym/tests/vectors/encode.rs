use std::collections::BTreeSet;

use product_gym::ids::MovementId;
use product_gym::movement::Movement;
use product_gym::plan::{Plan, PlanEntry};
use product_gym::reads::history::{History, HistoryMovement, HistoryPage, HistoryWorkout};
use product_gym::reads::last_time::{LastSet, LastTime};
use product_gym::reads::progress::{Mark, MovementFact, PerformedSet, Progress};
use product_gym::reads::record::MovementRecord;
use product_gym::reads::review::{Comparison, PersonalRecord, RecordKind, Review, TopSet};
use product_gym::reads::stats::Statistics;
use product_gym::time::{EpochMillis, Zone};
use product_gym::values::{Name, SetNumber};
use product_gym::workout::{Finish, NotedSet};
use serde_json::{Map, Value, json};

use crate::decode::Log;

// Whether two answers are one, numbers by their value: the file writes 100.0 and 100 alike.
pub fn is_same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left.iter().zip(right).all(|(left, right)| is_same(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, value)| right.get(key).is_some_and(|other| is_same(value, other)))
        }
        (left, right) => left == right,
    }
}

// An object without the members that say nothing.
fn object(members: Vec<(&str, Option<Value>)>) -> Value {
    let members: Map<String, Value> = members
        .into_iter()
        .filter_map(|(name, value)| value.map(|value| (name.to_owned(), value)))
        .collect();
    Value::Object(members)
}

fn mark(mark: &Mark) -> Value {
    object(vec![
        ("at", Some(json!(mark.at().millis()))),
        ("weightKg", Some(json!(mark.load().kg()))),
        ("reps", Some(json!(mark.reps().count()))),
        ("e1rm", mark.estimate_kg().map(Value::from)),
    ])
}

fn marks(all: &[Mark]) -> Option<Value> {
    (!all.is_empty()).then(|| all.iter().map(mark).collect())
}

pub fn statistics(statistics: &Statistics) -> Value {
    let weeks: Vec<Value> = statistics
        .weeks()
        .iter()
        .map(|week| {
            json!({
                "startedAt": week.week().start().millis(),
                "sessions": week.workout_count(),
                "workingSets": week.set_count(),
            })
        })
        .collect();
    let movements: Vec<Value> = statistics
        .movements()
        .iter()
        .map(|line| {
            object(vec![
                ("exerciseId", Some(json!(line.movement().as_str()))),
                (
                    "lastTrainedAt",
                    Some(json!(line.last_trained_at().millis())),
                ),
                ("points", marks(line.tops())),
                ("bestE1rm", line.best().as_ref().map(mark)),
                ("heaviest", Some(mark(&line.heaviest()))),
            ])
        })
        .collect();

    json!({ "weeks": weeks, "movements": movements })
}

pub fn last_sets(last_sets: &[LastSet]) -> Value {
    last_sets
        .iter()
        .map(|set| {
            json!({
                "exerciseId": set.movement().as_str(),
                "weightKg": set.load().kg(),
                "reps": set.reps().count(),
                "at": set.at().millis(),
            })
        })
        .collect()
}

pub fn last_time(movement: &MovementId, last_time: Option<&LastTime>) -> Value {
    let Some(last_time) = last_time else {
        return json!({ "exerciseId": movement.as_str() });
    };

    let workout = last_time.workout();
    let session = object(vec![
        ("id", Some(json!(workout.id().as_str()))),
        ("startedAt", Some(json!(workout.started_at().millis()))),
        (
            "finishedAt",
            workout.finish().as_ref().map(Finish::at).map(|at| json!(at.millis())),
        ),
        ("routineId", workout.routine().map(|id| json!(id.as_str()))),
        ("plan", workout.plan().map(plan)),
        ("routineName", workout.display_name().map(Value::from)),
    ]);
    object(vec![
        ("exerciseId", Some(json!(movement.as_str()))),
        ("session", Some(session)),
        ("routine", workout.shown_name().map(Value::from)),
        ("sets", Some(last_time.sets().iter().map(set).collect())),
    ])
}

fn plan(plan: &Plan) -> Value {
    json!({
        "routine": plan.routine_name(),
        "entries": plan.entries().iter().map(entry).collect::<Vec<_>>(),
    })
}

fn entry(entry: &PlanEntry) -> Value {
    object(vec![
        ("exerciseId", Some(json!(entry.movement().as_str()))),
        ("sets", targets(entry)),
        (
            "restSeconds",
            entry.targets().rest().map(|rest| json!(rest.count())),
        ),
    ])
}

fn targets(entry: &PlanEntry) -> Option<Value> {
    entry.targets().sets().map(|sets| {
        sets.iter()
            .map(|set| {
                object(vec![
                    ("reps", set.reps().map(|reps| json!(reps.count()))),
                    ("weightKg", set.load().map(|load| json!(load.kg()))),
                ])
            })
            .collect()
    })
}

fn set(noted: &NotedSet) -> Value {
    let set = noted.set();
    object(vec![
        ("id", Some(json!(set.id().as_str()))),
        ("exerciseId", Some(json!(set.movement().as_str()))),
        (
            "setNumber",
            set.number().map(SetNumber::count).map(Value::from),
        ),
        ("weightKg", Some(json!(set.load().kg()))),
        ("reps", Some(json!(set.reps().count()))),
        ("note", Some(json!(noted.note()))),
        ("completedAt", Some(json!(set.completed_at().millis()))),
    ])
}

pub fn record(record: &MovementRecord, log: &Log) -> Value {
    let names: Vec<&str> = record.routine_names().iter().map(Name::as_str).collect();
    let recent_days: Vec<Value> = record
        .recent_days()
        .iter()
        .map(|day| {
            let sets = day.sets().iter().map(|done| set(log.noted_set(done)));
            json!({
                "sessionId": day.workout().as_str(),
                "startedAt": day.started_at().millis(),
                "sets": sets.collect::<Vec<_>>(),
            })
        })
        .collect();

    object(vec![
        ("exercise", Some(movement(record.movement()))),
        ("routineCount", Some(json!(names.len()))),
        ("routines", (!names.is_empty()).then(|| json!(names))),
        ("sessionCount", Some(json!(record.workout_count()))),
        ("bestE1rm", record.best().as_ref().map(mark)),
        ("heaviest", record.heaviest().as_ref().map(mark)),
        ("e1rmSeries", marks(record.recent_estimates())),
        ("records", marks(record.ladder())),
        (
            "recentDays",
            (!recent_days.is_empty()).then(|| json!(recent_days)),
        ),
    ])
}

fn movement(movement: &Movement) -> Value {
    let aliases: Vec<&str> =
        movement.aliases().names().iter().map(|alias| alias.as_str()).collect();
    object(vec![
        ("id", Some(json!(movement.id().as_str()))),
        ("name", Some(json!(movement.name().as_str()))),
        ("pattern", Some(json!(movement.pattern().name()))),
        ("equipment", Some(json!(movement.equipment().name()))),
        ("stepKg", Some(json!(movement.step().kg()))),
        ("custom", Some(json!(movement.is_own()))),
        ("aliases", (!aliases.is_empty()).then(|| json!(aliases))),
        (
            "loadCount",
            movement.dumbbells().map(|dumbbells| json!(dumbbells.count())),
        ),
    ])
}

pub fn review(review: &Review) -> Value {
    let stats = json!({
        "durationMs": u64::try_from(review.length().as_millis()).unwrap(),
        "workingSets": review.set_count(),
        "topE1rm": review.top_estimate_kg(),
    });

    object(vec![
        ("stats", Some(stats)),
        ("slight", Some(json!(review.is_slight()))),
        ("record", review.record().map(personal_record)),
        ("against", review.comparison().map(comparison)),
    ])
}

fn personal_record(record: &PersonalRecord) -> Value {
    let value = |mark: Mark| match record.kind() {
        RecordKind::Estimate => json!(mark.estimate_kg()),
        RecordKind::Heaviest => json!(mark.load().kg()),
        RecordKind::RepsAtLoad => json!(mark.reps().count()),
    };

    json!({
        "kind": record.kind().name(),
        "exerciseId": record.movement().as_str(),
        "value": value(record.mark()),
        "weightKg": record.mark().load().kg(),
        "reps": record.mark().reps().count(),
        "previous": value(record.previous()),
        "previousAt": record.previous().at().millis(),
    })
}

fn comparison(comparison: &Comparison) -> Value {
    let top = |top: TopSet| {
        json!({
            "weightKg": top.load().kg(),
            "reps": top.reps().count(),
            "sets": top.count(),
        })
    };
    let previous = comparison.previous();
    let movements: Vec<Value> = comparison
        .movements()
        .iter()
        .map(|movement| {
            let planned = movement.planned().map(|entry| object(vec![("sets", targets(entry))]));
            object(vec![
                ("exerciseId", Some(json!(movement.movement().as_str()))),
                ("now", Some(top(movement.now()))),
                ("before", movement.before().map(top)),
                ("planned", planned),
            ])
        })
        .collect();

    let routine = previous.plan().map(Plan::routine_name).filter(|name| !name.is_empty());
    object(vec![
        ("sessionId", Some(json!(previous.id().as_str()))),
        ("routine", routine.map(Value::from)),
        ("startedAt", Some(json!(previous.started_at().millis()))),
        ("movements", Some(json!(movements))),
    ])
}

pub fn history(history: &History, page: &HistoryPage<'_>, zone: &dyn Zone) -> Value {
    let movements = history.movements();
    let movements = movements.iter().map(|facet| {
        object(vec![
            ("id", Some(json!(facet.id().as_str()))),
            ("name", Some(json!(facet.name().unwrap_or_default()))),
            (
                "equipment",
                facet.movement().map(|movement| json!(movement.equipment().name())),
            ),
            ("sessions", Some(json!(facet.workout_count()))),
        ])
    });
    let routines = history.routines();
    let routines = routines.iter().map(|facet| {
        json!({
            "id": facet.id().as_str(),
            "name": facet.name().unwrap_or_default(),
            "sessions": facet.workout_count(),
        })
    });
    let months = history.months(zone);
    let months = months
        .iter()
        .map(|month| json!({ "month": month.month().text(), "sessions": month.workout_count() }));

    let totals = history.totals();
    let last = page.workouts().last().filter(|_| page.has_more());
    json!({
        "sessions": page.workouts().iter().map(history_workout).collect::<Vec<_>>(),
        "summary": {
            "sessions": totals.workout_count(),
            "sets": totals.set_count(),
            "reps": totals.rep_count(),
            "tonnageKg": totals.tonnage_kg(),
        },
        "months": months.collect::<Vec<_>>(),
        "exercises": movements.collect::<Vec<_>>(),
        "routines": routines.collect::<Vec<_>>(),
        "next": last.map(HistoryWorkout::workout).map(|last| {
            json!({ "before": last.started_at().millis(), "beforeId": last.id().as_str() })
        }),
    })
}

fn history_workout(read: &HistoryWorkout) -> Value {
    let workout = read.workout();
    let totals = read.totals(None);
    let name = |id: &MovementId| {
        read.movement(id).map(HistoryMovement::name).unwrap_or_default().to_owned()
    };

    let performed: BTreeSet<&MovementId> = read.logged().movements().into_iter().collect();
    let names: BTreeSet<String> = performed.iter().copied().map(name).collect();
    let movements = performed.into_iter().map(|id| {
        let totals = read.totals(Some(id));
        json!({
            "exerciseId": id.as_str(),
            "sets": totals.set_count(),
            "reps": totals.rep_count(),
            "tonnageKg": totals.tonnage_kg(),
        })
    });
    let sets = read.sets().iter().map(|set| {
        object(vec![
            ("id", Some(json!(set.id().as_str()))),
            ("exerciseId", Some(json!(set.movement().as_str()))),
            ("exercise", Some(json!(name(set.movement())))),
            (
                "setNumber",
                set.number().map(SetNumber::count).map(Value::from),
            ),
            ("weightKg", Some(json!(set.load().kg()))),
            ("reps", Some(json!(set.reps().count()))),
            ("completedAt", Some(json!(set.completed_at().millis()))),
        ])
    });

    object(vec![
        ("id", Some(json!(workout.id().as_str()))),
        ("startedAt", Some(json!(workout.started_at().millis()))),
        (
            "finishedAt",
            workout.finish().as_ref().map(Finish::at).map(|at| json!(at.millis())),
        ),
        (
            "routineId",
            workout.history_routine().map(|id| json!(id.as_str())),
        ),
        (
            "routineName",
            Some(json!(workout.shown_name().unwrap_or_default())),
        ),
        ("setCount", Some(json!(totals.set_count()))),
        ("workingSetCount", Some(json!(totals.set_count()))),
        ("reps", Some(json!(totals.rep_count()))),
        ("tonnageKg", Some(json!(totals.tonnage_kg()))),
        ("exerciseNames", Some(json!(names))),
        ("movements", Some(movements.collect())),
        ("sets", Some(sets.collect())),
    ])
}

pub fn progress(progress: &Progress, as_of: EpochMillis) -> Value {
    let workouts = progress.workouts().iter().map(|workout| {
        let movements = workout.movements().iter().map(movement_fact);
        json!({
            "sessionId": workout.workout().as_str(),
            "startedAt": workout.started_at().millis(),
            "movements": movements.collect::<Vec<_>>(),
        })
    });

    json!({ "asOf": as_of.millis(), "sessions": workouts.collect::<Vec<_>>() })
}

fn movement_fact(fact: &MovementFact) -> Value {
    let estimated = fact.best_estimated().map(|set| {
        let mut estimated = performed_set(set);
        estimated["e1rm"] = json!(set.estimate().and_then(|estimate| estimate.kg()));
        estimated
    });
    // Told only where some estimate is no number.
    let incomplete = (!fact.is_every_estimate_known()).then_some(json!(false));

    object(vec![
        ("exerciseId", Some(json!(fact.movement().as_str()))),
        ("workingSetCount", Some(json!(fact.set_count()))),
        ("heaviest", Some(performed_set(fact.heaviest()))),
        ("mostReps", fact.most_reps_unloaded().map(performed_set)),
        ("estimate", estimated),
        ("estimatesComplete", incomplete),
    ])
}

fn performed_set(performed: &PerformedSet) -> Value {
    json!({
        "setId": performed.set().as_str(),
        "weightKg": performed.load().kg(),
        "reps": performed.reps().count(),
    })
}
