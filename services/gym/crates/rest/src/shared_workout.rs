use domain::reads::history::{HistoryMovement, HistoryWorkout};
use domain::values::SetNumber;
use serde::Serialize;

// One workout as whoever has its link reads it: what was done and what was noted of it, by no id and no name.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedWorkoutOut {
    started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    finished_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine: Option<String>,
    sets: Vec<SharedSetOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSetOut {
    exercise: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_number: Option<u32>,
    weight_kg: f64,
    reps: u32,
    note: String,
    completed_at: u64,
}

impl From<&HistoryWorkout> for SharedWorkoutOut {
    fn from(shared: &HistoryWorkout) -> Self {
        let workout = shared.workout();
        let sets = shared.sets().iter().map(|set| {
            let exercise = shared.movement(set.movement()).map(HistoryMovement::name);
            SharedSetOut {
                exercise: exercise.unwrap_or_default().to_owned(),
                set_number: set.number().map(SetNumber::count),
                weight_kg: set.load().kg(),
                reps: set.reps().count(),
                note: set.note().to_owned(),
                completed_at: set.completed_at().millis(),
            }
        });

        Self {
            started_at: workout.started_at().millis(),
            finished_at: workout.finish().map(|finish| finish.at().millis()),
            routine: workout.shown_name().map(str::to_owned),
            sets: sets.collect(),
        }
    }
}
