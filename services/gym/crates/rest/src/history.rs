use std::collections::BTreeSet;

use product_gym::ids::MovementId;
use product_gym::reads::history::{
    History, HistoryMonth, HistoryMovement, HistoryPage, HistoryTotals, HistoryWorkout,
    MovementFacet, RoutineFacet,
};
use product_gym::share::LogShare;
use product_gym::time::{EpochMillis, Zone};
use product_gym::values::SetNumber;
use serde::Serialize;

use crate::log_share::ShareTermsOut;
use crate::progress::ProgressOut;

// A page of the finished workouts a filter admits, and what is said of all of them. No note and no plan is in it.
#[derive(Serialize)]
pub struct HistoryOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    share: Option<ShareTermsOut>,
    sessions: Vec<HistoryWorkoutOut>,
    summary: SummaryOut,
    months: Vec<MonthOut>,
    exercises: Vec<MovementFacetOut>,
    routines: Vec<RoutineFacetOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<ProgressOut>,
    next: Option<NextOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryWorkoutOut {
    id: String,
    started_at: u64,
    finished_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routine_id: Option<String>,
    routine_name: String,
    set_count: usize,
    working_set_count: usize,
    reps: u64,
    tonnage_kg: Option<f64>,
    exercise_names: Vec<String>,
    movements: Vec<MovementTotalsOut>,
    sets: Vec<HistorySetOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementTotalsOut {
    exercise_id: String,
    sets: usize,
    reps: u64,
    tonnage_kg: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistorySetOut {
    id: String,
    exercise_id: String,
    exercise: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_number: Option<u32>,
    weight_kg: f64,
    reps: u32,
    completed_at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryOut {
    sessions: usize,
    sets: usize,
    reps: u64,
    tonnage_kg: Option<f64>,
}

#[derive(Serialize)]
pub struct MonthOut {
    month: String,
    sessions: usize,
}

#[derive(Serialize)]
pub struct MovementFacetOut {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    equipment: Option<&'static str>,
    sessions: usize,
}

#[derive(Serialize)]
pub struct RoutineFacetOut {
    id: String,
    name: String,
    sessions: usize,
}

// Where the next page resumes: before the workout this one ends with.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextOut {
    before: u64,
    before_id: String,
}

impl HistoryOut {
    pub fn new(history: &History, page: &HistoryPage<'_>, zone: &dyn Zone) -> Self {
        let last = page.workouts().last().filter(|_| page.has_more());

        Self {
            share: None,
            sessions: page.workouts().iter().map(HistoryWorkoutOut::from).collect(),
            summary: SummaryOut::from(history.totals()),
            months: history.months(zone).into_iter().map(MonthOut::from).collect(),
            exercises: history.movements().iter().map(MovementFacetOut::from).collect(),
            routines: history.routines().iter().map(RoutineFacetOut::from).collect(),
            progress: None,
            next: last.map(NextOut::from),
        }
    }

    // Of the whole history, whatever page of it this is.
    pub fn with_progress(self, history: &History, as_of: EpochMillis) -> Self {
        Self {
            progress: Some(ProgressOut::new(&history.progress(), as_of)),
            ..self
        }
    }

    pub fn with_share(self, share: &LogShare) -> Self {
        Self {
            share: Some(ShareTermsOut::from(share)),
            ..self
        }
    }
}

impl From<&HistoryWorkout> for HistoryWorkoutOut {
    fn from(read: &HistoryWorkout) -> Self {
        let workout = read.workout();
        let totals = read.totals(None);

        let performed: BTreeSet<&MovementId> = read.logged().movements().into_iter().collect();
        let names: BTreeSet<&str> = performed
            .iter()
            .map(|id| read.movement(id).map(HistoryMovement::name).unwrap_or_default())
            .collect();
        let movements = performed.into_iter().map(|id| {
            let totals = read.totals(Some(id));
            MovementTotalsOut {
                exercise_id: id.as_str().to_owned(),
                sets: totals.set_count(),
                reps: totals.rep_count(),
                tonnage_kg: totals.tonnage_kg(),
            }
        });
        let sets = read.sets().iter().map(|set| {
            let exercise = read.movement(set.movement()).map(HistoryMovement::name);
            HistorySetOut {
                id: set.id().as_str().to_owned(),
                exercise_id: set.movement().as_str().to_owned(),
                exercise: exercise.unwrap_or_default().to_owned(),
                set_number: set.number().map(SetNumber::count),
                weight_kg: set.load().kg(),
                reps: set.reps().count(),
                completed_at: set.completed_at().millis(),
            }
        });

        Self {
            id: workout.id().as_str().to_owned(),
            started_at: workout.started_at().millis(),
            finished_at: workout.finish().map(|finish| finish.at().millis()),
            routine_id: workout.history_routine().map(|routine| routine.as_str().to_owned()),
            routine_name: workout.shown_name().unwrap_or_default().to_owned(),
            set_count: totals.set_count(),
            working_set_count: totals.set_count(),
            reps: totals.rep_count(),
            tonnage_kg: totals.tonnage_kg(),
            exercise_names: names.into_iter().map(str::to_owned).collect(),
            movements: movements.collect(),
            sets: sets.collect(),
        }
    }
}

impl From<HistoryTotals> for SummaryOut {
    fn from(totals: HistoryTotals) -> Self {
        Self {
            sessions: totals.workout_count(),
            sets: totals.set_count(),
            reps: totals.rep_count(),
            tonnage_kg: totals.tonnage_kg(),
        }
    }
}

impl From<HistoryMonth> for MonthOut {
    fn from(month: HistoryMonth) -> Self {
        Self {
            month: month.month().text(),
            sessions: month.workout_count(),
        }
    }
}

impl From<&MovementFacet> for MovementFacetOut {
    fn from(facet: &MovementFacet) -> Self {
        Self {
            id: facet.id().as_str().to_owned(),
            name: facet.name().unwrap_or_default().to_owned(),
            equipment: facet.movement().map(|movement| movement.equipment().name()),
            sessions: facet.workout_count(),
        }
    }
}

impl From<&RoutineFacet> for RoutineFacetOut {
    fn from(facet: &RoutineFacet) -> Self {
        Self {
            id: facet.id().as_str().to_owned(),
            name: facet.name().unwrap_or_default().to_owned(),
            sessions: facet.workout_count(),
        }
    }
}

impl From<&HistoryWorkout> for NextOut {
    fn from(last: &HistoryWorkout) -> Self {
        Self {
            before: last.workout().started_at().millis(),
            before_id: last.workout().id().as_str().to_owned(),
        }
    }
}
