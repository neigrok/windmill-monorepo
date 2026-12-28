use product_gym::plan::{SetTarget, Targets};
use product_gym::reads::estimate::Estimate;
use product_gym::reads::log::LogRow;
use product_gym::reads::progress::{Mark, MovementFact, PerformedSet};
use product_gym::reads::review::{
    ComparedMovement, Comparison, PersonalRecord, RecordKind, Review, TopSet,
};
use product_gym::reads::stats::{MovementLine, TrainedWeek};
use product_gym::workout::{NotedSet, Workout};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::records::{Instant, Kilograms, PlanLines};

// The log as the model reads it, in the words the gym's catalog states. An estimate is stated to one decimal, and one that is no number is null.
pub struct LogDocument;

impl LogDocument {
    pub fn workout(workout: &Workout) -> Json {
        let mut told = LogDocument::dates(workout);
        if let Some(plan) = workout.plan() {
            told = told.json("plan", PlanLines::written_plan(plan));
        }
        if let Some(name) = workout.display_name() {
            told = told.str("routineName", name);
        }

        told.object()
    }

    // A set has its number once the account has given it one.
    pub fn set(noted: &NotedSet) -> Json {
        let set = noted.set();
        let told = ObjectBuilder::new()
            .str("id", set.id().as_str())
            .str("exerciseId", set.movement().as_str())
            .json("weightKg", Kilograms::written(set.load().kg()))
            .count("reps", u64::from(set.reps().count()))
            .str("note", noted.note())
            .json("completedAt", Instant::written(set.completed_at()));

        let told = match set.number() {
            Some(number) => told.count("setNumber", u64::from(number.count())),
            None => told,
        };
        told.object()
    }

    // A workout as the log lists it, under the name it went by that day.
    pub fn row(row: &LogRow) -> Json {
        let names = row.movement_names().iter().map(|name| Json::String(name.as_str().into()));
        let movements = row.progress().movements().iter().map(LogDocument::fact);
        let set_count = row.set_count() as u64;

        let mut told = LogDocument::dates(row.workout())
            .count("setCount", set_count)
            .count("workingSetCount", set_count)
            .json(
                "tonnageKg",
                row.tonnage_kg().map_or(Json::Null, Kilograms::written),
            )
            .json("exercises", Json::Array(names.collect()))
            .bool("record", row.earned_record())
            .bool("closedItself", row.closed_itself())
            .json(
                "topE1rm",
                LogDocument::estimate(row.progress().top_estimate_kg()),
            )
            .json("movements", Json::Array(movements.collect()));
        if let Some(name) = row.workout().shown_name().filter(|name| !name.is_empty()) {
            told = told.str("routineName", name);
        }
        if let Some(top) = row.progress().heaviest() {
            let set = LogDocument::performed(top.heaviest());
            let set = set.str("exerciseId", top.movement().as_str());
            told = told.json("topSet", set.object());
        }

        told.object()
    }

    pub fn review(review: &Review) -> Json {
        let length = u64::try_from(review.length().as_millis()).unwrap_or(u64::MAX);
        let stats = ObjectBuilder::new()
            .count("durationMs", length)
            .count("workingSets", review.set_count() as u64)
            .json("topE1rm", LogDocument::estimate(review.top_estimate_kg()));

        let mut told =
            ObjectBuilder::new().json("stats", stats.object()).bool("slight", review.is_slight());
        if let Some(record) = review.record() {
            told = told.json("record", LogDocument::record(record));
        }
        if let Some(comparison) = review.comparison() {
            told = told.json("against", LogDocument::comparison(comparison));
        }

        told.object()
    }

    pub fn week(week: &TrainedWeek) -> Json {
        ObjectBuilder::new()
            .json("startedAt", Instant::written(week.week().start()))
            .count("sessions", week.workout_count() as u64)
            .count("workingSets", week.set_count() as u64)
            .object()
    }

    pub fn movement(line: &MovementLine) -> Json {
        let tops = line.tops().iter().map(LogDocument::mark);
        let told = ObjectBuilder::new()
            .str("exerciseId", line.movement().as_str())
            .json("lastTrainedAt", Instant::written(line.last_trained_at()))
            .json("points", Json::Array(tops.collect()))
            .json("heaviest", LogDocument::mark(&line.heaviest()));

        let told = match line.best() {
            Some(best) => told.json("bestE1rm", LogDocument::mark(&best)),
            None => told,
        };
        told.object()
    }

    fn dates(workout: &Workout) -> ObjectBuilder {
        let mut told = ObjectBuilder::new()
            .str("id", workout.id().as_str())
            .json("startedAt", Instant::written(workout.started_at()));
        if let Some(finish) = workout.finish() {
            told = told.json("finishedAt", Instant::written(finish.at()));
        }
        if let Some(routine) = workout.routine() {
            told = told.str("routineId", routine.as_str());
        }

        told
    }

    fn fact(fact: &MovementFact) -> Json {
        ObjectBuilder::new()
            .str("exerciseId", fact.movement().as_str())
            .json("topSet", LogDocument::performed(fact.heaviest()).object())
            .json("topE1rm", LogDocument::estimate(fact.top_estimate_kg()))
            .object()
    }

    fn performed(set: &PerformedSet) -> ObjectBuilder {
        ObjectBuilder::new()
            .json("weightKg", Kilograms::written(set.load().kg()))
            .count("reps", u64::from(set.reps().count()))
    }

    // What a workout did that none before it had, and the number it passed, both in the measure of the record.
    fn record(record: &PersonalRecord) -> Json {
        let measured = |mark: Mark| match record.kind() {
            RecordKind::Estimate => LogDocument::estimate(mark.estimate_kg()),
            RecordKind::Heaviest => Kilograms::written(mark.load().kg()),
            RecordKind::RepsAtLoad => Json::Number(Number::count(u64::from(mark.reps().count()))),
        };

        ObjectBuilder::new()
            .str("kind", record.kind().name())
            .str("exerciseId", record.movement().as_str())
            .json("value", measured(record.mark()))
            .json("weightKg", Kilograms::written(record.mark().load().kg()))
            .count("reps", u64::from(record.mark().reps().count()))
            .json("previous", measured(record.previous()))
            .json("previousAt", Instant::written(record.previous().at()))
            .object()
    }

    fn comparison(comparison: &Comparison) -> Json {
        let previous = comparison.previous();
        let movements = comparison.movements().iter().map(LogDocument::compared);
        let told = ObjectBuilder::new()
            .str("sessionId", previous.id().as_str())
            .json("startedAt", Instant::written(previous.started_at()))
            .json("movements", Json::Array(movements.collect()));

        let told = match previous.shown_name().filter(|name| !name.is_empty()) {
            Some(name) => told.str("routine", name),
            None => told,
        };
        told.object()
    }

    fn compared(movement: &ComparedMovement) -> Json {
        let top = |top: TopSet| {
            ObjectBuilder::new()
                .json("weightKg", Kilograms::written(top.load().kg()))
                .count("reps", u64::from(top.reps().count()))
                .count("sets", top.count() as u64)
                .object()
        };

        let mut told = ObjectBuilder::new()
            .str("exerciseId", movement.movement().as_str())
            .json("now", top(movement.now()));
        if let Some(before) = movement.before() {
            told = told.json("before", top(before));
        }
        if let Some(planned) = movement.planned() {
            // The rest between sets is no part of what a workout is compared by.
            let asked = Targets::new(planned.targets().sets().map(<[SetTarget]>::to_vec), None);
            let asked = PlanLines::with_targets(ObjectBuilder::new(), &asked);
            told = told.json("planned", asked.object());
        }

        told.object()
    }

    fn mark(mark: &Mark) -> Json {
        let told = ObjectBuilder::new()
            .json("at", Instant::written(mark.at()))
            .json("weightKg", Kilograms::written(mark.load().kg()))
            .count("reps", u64::from(mark.reps().count()));

        let told = match mark.stated_kg() {
            Some(kg) => told.json("e1rm", Kilograms::written(kg)),
            None => told,
        };
        told.object()
    }

    fn estimate(kg: Option<f64>) -> Json {
        kg.map(Estimate::stated).map_or(Json::Null, Kilograms::written)
    }
}
