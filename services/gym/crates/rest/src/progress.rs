use product_gym::reads::progress::{MovementFact, PerformedSet, Progress, WorkoutProgress};
use product_gym::time::EpochMillis;
use serde::Serialize;

// The facts a reader draws progress from: every finished workout that holds a set, oldest first.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressOut {
    as_of: u64,
    sessions: Vec<WorkoutProgressOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutProgressOut {
    session_id: String,
    started_at: u64,
    movements: Vec<MovementFactOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementFactOut {
    exercise_id: String,
    working_set_count: u32,
    heaviest: PerformedSetOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    most_reps: Option<PerformedSetOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimate: Option<EstimatedSetOut>,
    // Sent only as false: some set's estimate is no number, so the ones there are do not tell the whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    estimates_complete: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformedSetOut {
    set_id: String,
    weight_kg: f64,
    reps: u32,
}

#[derive(Serialize)]
pub struct EstimatedSetOut {
    #[serde(flatten)]
    set: PerformedSetOut,
    e1rm: Option<f64>,
}

impl ProgressOut {
    pub fn new(progress: &Progress, as_of: EpochMillis) -> Self {
        Self {
            as_of: as_of.millis(),
            sessions: progress.workouts().iter().map(WorkoutProgressOut::from).collect(),
        }
    }
}

impl From<&WorkoutProgress> for WorkoutProgressOut {
    fn from(workout: &WorkoutProgress) -> Self {
        Self {
            session_id: workout.workout().as_str().to_owned(),
            started_at: workout.started_at().millis(),
            movements: workout.movements().iter().map(MovementFactOut::from).collect(),
        }
    }
}

impl From<&MovementFact> for MovementFactOut {
    fn from(fact: &MovementFact) -> Self {
        Self {
            exercise_id: fact.movement().as_str().to_owned(),
            working_set_count: fact.set_count(),
            heaviest: PerformedSetOut::from(fact.heaviest()),
            most_reps: fact.most_reps_unloaded().map(PerformedSetOut::from),
            estimate: fact.best_estimated().map(EstimatedSetOut::from),
            estimates_complete: (!fact.is_every_estimate_known()).then_some(false),
        }
    }
}

impl From<&PerformedSet> for PerformedSetOut {
    fn from(set: &PerformedSet) -> Self {
        Self {
            set_id: set.set().as_str().to_owned(),
            weight_kg: set.load().kg(),
            reps: set.reps().count(),
        }
    }
}

impl From<&PerformedSet> for EstimatedSetOut {
    fn from(set: &PerformedSet) -> Self {
        Self {
            set: PerformedSetOut::from(set),
            e1rm: set.estimate().and_then(|estimate| estimate.kg()),
        }
    }
}
