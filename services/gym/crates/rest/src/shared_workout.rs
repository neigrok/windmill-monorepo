use product_gym::reads::shared_workout::SharedWorkout;
use product_gym::values::SetNumber;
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

impl From<&SharedWorkout> for SharedWorkoutOut {
    fn from(shared: &SharedWorkout) -> Self {
        let workout = shared.workout();
        let sets = shared.sets().iter().map(|noted| {
            let set = noted.set();
            SharedSetOut {
                exercise: shared.movement_name(set.movement()).unwrap_or_default().to_owned(),
                set_number: set.number().map(SetNumber::count),
                weight_kg: set.load().kg(),
                reps: set.reps().count(),
                note: noted.note().to_owned(),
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
