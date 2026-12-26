use product_gym::ids::{MovementId, RoutineId, WorkoutId};
use product_gym::reads::estimate::Estimate;
use product_gym::reads::history::{HistoryFilter, PageCursor, PageLimit};
use product_gym::reads::last_time::{LastSet, LastTime};
use product_gym::reads::progress::Progress;
use product_gym::reads::record::MovementRecord;
use product_gym::reads::review::Review;
use product_gym::reads::stats::Statistics;
use product_gym::time::{EpochMillis, Period};
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::LoggedWorkout;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::CaseError;
use crate::gym::answers;
use crate::gym::log::{DrawnRecords, Log};
use crate::verdict::Verdict;

pub fn answer_cases(text: &str) -> Result<Verdict, CaseError> {
    let cases: Vec<Case> = serde_json::from_str(text)?;

    let mut verdict = Verdict::default();
    for case in cases {
        if let Some(answered) = case.input.answer()? {
            verdict = verdict.with_answer(&case.name, &case.expect.result, &answered);
        }
    }
    Ok(verdict)
}

#[derive(Deserialize)]
struct Case {
    name: String,
    input: ReadCall,
    expect: Expected,
}

#[derive(Deserialize)]
struct Expected {
    result: Value,
}

#[derive(Deserialize)]
struct ReadCall {
    read: String,
    input: Value,
    #[serde(default)]
    records: Value,
    now: u64,
}

impl ReadCall {
    // None where the read is a device's alone.
    fn answer(&self) -> Result<Option<Value>, CaseError> {
        match self.read.as_str() {
            "GymEstimate" => {
                let set = SetFact::deserialize(&self.input)?;
                let estimate = set.estimate()?;
                Ok(Some(json!(estimate.and_then(|estimate| estimate.kg()))))
            }
            "GymEstimateScore" => {
                let pair = SetPair::deserialize(&self.input)?;
                let left = pair.left.estimate()?.as_ref().map(Estimate::score);
                let right = pair.right.estimate()?.as_ref().map(Estimate::score);
                let ranked = left.zip(right).map(|(left, right)| left.compare(&right) as i8);
                Ok(Some(json!(ranked)))
            }
            "StatsProgress" => {
                let log = self.log()?;
                let workouts: Vec<&LoggedWorkout> = log.workouts().iter().collect();
                let progress = Progress::new(&workouts);
                Ok(Some(answers::progress(&progress, self.now())))
            }
            "TrainingHistory" => HistoryCall::deserialize(&self.input)?.answer(self),
            "BodyweightReps"
            | "Consistency"
            | "ExpectedLoads"
            | "GymVolume"
            | "LastTime"
            | "MovementProgress"
            | "Prefill"
            | "ProgressCompleteness"
            | "ProgressRecords"
            | "Readout"
            | "RestTarget"
            | "SessionReadout"
            | "TrainingLog" => Ok(None),
            read => Err(CaseError::Unnamed {
                read: read.to_owned(),
            }),
        }
    }

    fn log(&self) -> Result<Log, CaseError> {
        Log::new(DrawnRecords::deserialize(&self.records)?)
    }

    fn now(&self) -> EpochMillis {
        EpochMillis::new(self.now)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetFact {
    weight_kg: f64,
    reps: i64,
}

impl SetFact {
    fn estimate(&self) -> Result<Option<Estimate>, CaseError> {
        let load = HeldLoad::new(self.weight_kg)?;
        let reps = Reps::new(self.reps)?;
        Ok(Estimate::new(load, reps))
    }
}

#[derive(Deserialize)]
struct SetPair {
    left: SetFact,
    right: SetFact,
}

#[derive(Deserialize)]
struct HistoryCall {
    method: String,
    args: Vec<Value>,
}

impl HistoryCall {
    fn answer(&self, call: &ReadCall) -> Result<Option<Value>, CaseError> {
        match self.method.as_str() {
            "review" => {
                let log = call.log()?;
                let review = Review::new(log.workout(self.named())?, log.workouts());
                Ok(Some(answers::review(&review)))
            }
            "stats" => {
                let log = call.log()?;
                Ok(Some(answers::statistics(&Statistics::new(log.workouts()))))
            }
            "lastTime" => {
                let log = call.log()?;
                let movement = MovementId::new(self.named())?;
                let last_time = LastTime::new(&movement, log.noted_workouts());
                Ok(Some(answers::last_time(&movement, last_time.as_ref())))
            }
            "lastSets" => {
                let log = call.log()?;
                Ok(Some(answers::last_sets(&LastSet::all(log.workouts()))))
            }
            "record" => {
                let log = call.log()?;
                let movement = log.movement(self.named())?;
                let record =
                    MovementRecord::new(movement, log.routines(), log.workouts(), call.now());
                Ok(Some(answers::record(&record, &log)))
            }
            "history" => {
                let asked = match self.args.first() {
                    Some(asked) => HistoryAsk::deserialize(asked)?,
                    None => HistoryAsk::default(),
                };
                let history = call.log()?.history(&asked.filter()?);
                let page = history.page(asked.cursor()?.as_ref(), asked.limit()?);
                Ok(Some(answers::history(&history, &page)))
            }
            "progress" => {
                let history = call.log()?.history(&HistoryFilter::new(Period::WHOLE));
                Ok(Some(answers::progress(&history.progress(), call.now())))
            }
            "bodyweight" | "exercises" | "notes" | "preferences" | "proposal" | "proposals"
            | "routine" | "routines" | "session" | "sessions" => Ok(None),
            method => Err(CaseError::Unnamed {
                read: format!("TrainingHistory.{method}"),
            }),
        }
    }

    // The record a call names, empty where it names none, which no record is found by.
    fn named(&self) -> &str {
        self.args.first().and_then(Value::as_str).unwrap_or_default()
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryAsk {
    exercise: Option<String>,
    routine: Option<String>,
    before: Option<u64>,
    before_id: Option<String>,
    limit: Option<usize>,
}

impl HistoryAsk {
    fn filter(&self) -> Result<HistoryFilter, CaseError> {
        let mut filter = HistoryFilter::new(Period::WHOLE);
        if let Some(movement) = &self.exercise {
            filter = filter.with_movement(MovementId::new(movement)?);
        }
        if let Some(routine) = &self.routine {
            filter = filter.with_routine(RoutineId::new(routine)?);
        }
        Ok(filter)
    }

    fn cursor(&self) -> Result<Option<PageCursor>, CaseError> {
        let last = self.before_id.as_deref().map(WorkoutId::new).transpose()?;
        let Some(before) = self.before else {
            return Ok(None);
        };

        Ok(Some(PageCursor::new(EpochMillis::new(before), last)?))
    }

    fn limit(&self) -> Result<PageLimit, CaseError> {
        match self.limit {
            Some(limit) => Ok(PageLimit::new(limit)?),
            None => Ok(PageLimit::DEFAULT),
        }
    }
}
