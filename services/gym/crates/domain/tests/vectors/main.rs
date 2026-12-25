#![cfg(test)]

mod coach_message;
mod decode;
mod encode;

use std::fs;
use std::path::Path;

use domain::reads::estimate::Estimate;
use domain::reads::history::HistoryFilter;
use domain::reads::last_time::{LastSet, LastTime};
use domain::reads::progress::Progress;
use domain::reads::record::MovementRecord;
use domain::reads::review::Review;
use domain::reads::stats::Statistics;
use domain::time::Period;
use domain::workout::LoggedWorkout;
use rest::history::HistoryOut;
use rest::progress::ProgressOut;
use serde_json::{Value, json};

use crate::decode::{HistoryAsk, Log, Utc};

#[test]
fn the_server_answers_every_training_read_it_claims_and_names_every_other_a_device_s() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/api-contract/gym/domain/training-reads.json");
    let cases: Vec<Value> = serde_json::from_str(&fs::read_to_string(corpus).unwrap()).unwrap();

    let mut claimed_count = 0;
    let mut failures = Vec::new();
    for case in &cases {
        let Some(answered) = answer(&case["input"]) else {
            continue;
        };
        claimed_count += 1;

        let expected = &case["expect"]["result"];
        if !encode::is_same(&answered, expected) {
            let name = &case["name"];
            failures.push(format!(
                "{name}\n  answered {answered}\n  expected {expected}"
            ));
        }
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(claimed_count, 59);
}

// None where the read is a device's alone.
fn answer(input: &Value) -> Option<Value> {
    let asked = &input["input"];
    match input["read"].as_str().unwrap() {
        "GymEstimate" => {
            let estimate = decode::estimate(asked);
            Some(json!(estimate.and_then(|estimate| estimate.kg())))
        }
        "GymEstimateScore" => {
            let left = decode::estimate(&asked["left"]).as_ref().map(Estimate::score);
            let right = decode::estimate(&asked["right"]).as_ref().map(Estimate::score);
            let ranked = left.zip(right).map(|(left, right)| left.compare(&right) as i8);
            Some(json!(ranked))
        }
        "StatsProgress" => {
            let log = Log::new(&input["records"]);
            let workouts: Vec<&LoggedWorkout> = log.workouts().iter().collect();
            let progress = Progress::new(&workouts);
            Some(json!(ProgressOut::new(
                &progress,
                decode::instant(&input["now"])
            )))
        }
        "TrainingHistory" => answer_history(input),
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
        | "TrainingLog" => None,
        read => panic!("{read} is neither the server's nor named a device's"),
    }
}

fn answer_history(input: &Value) -> Option<Value> {
    let log = Log::new(&input["records"]);
    let named = || input["input"]["args"][0].as_str().unwrap();

    match input["input"]["method"].as_str().unwrap() {
        "review" => {
            let workout = log.workout(named());
            let review = Review::new(workout, log.workouts());
            Some(encode::review(&review))
        }
        "stats" => Some(encode::statistics(&Statistics::new(log.workouts()))),
        "lastTime" => {
            let movement = decode::movement_id(named());
            let last_time = LastTime::new(&movement, log.noted_workouts());
            Some(encode::last_time(&movement, last_time.as_ref()))
        }
        "lastSets" => Some(encode::last_sets(&LastSet::all(log.workouts()))),
        "record" => {
            let movement = log.movement(named());
            let now = decode::instant(&input["now"]);
            let record = MovementRecord::new(movement, log.routines(), log.workouts(), now);
            Some(encode::record(&record, &log))
        }
        "history" => {
            let asked = HistoryAsk::new(&input["input"]["args"][0]);
            let history = log.history(asked.filter());
            let page = history.page(asked.cursor(), asked.limit());
            Some(json!(HistoryOut::new(&history, &page, &Utc)))
        }
        "progress" => {
            let progress = log.history(&HistoryFilter::new(Period::WHOLE)).progress();
            Some(json!(ProgressOut::new(
                &progress,
                decode::instant(&input["now"])
            )))
        }
        "bodyweight" | "exercises" | "notes" | "preferences" | "proposal" | "proposals"
        | "routine" | "routines" | "session" | "sessions" => None,
        method => panic!("{method} is neither the server's nor named a device's"),
    }
}
