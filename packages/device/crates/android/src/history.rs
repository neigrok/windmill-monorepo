use std::sync::Arc;

use device_gym::history::bodyweight::Bodyweight;
use device_gym::history::chart::{Chart, ChartWindow};
use device_gym::history::finished::{
    FinishedMovement, FinishedSet, FinishedWorkout, OffPlan, Planned,
};
use device_gym::history::log_page::{LogDay, LogPage, LogRow};
use device_gym::history::moments::MomentKind;
use device_gym::history::past::{DayWeight, History, PastWorkout};
use device_gym::history::record::{
    DatedSet, EstimatedSet, Headline, MovementRecord, RecordRow, Strength,
};
use device_kit::day::LocalDay;
use product_gym::body::BodyWeight;
use product_gym::ids::{MovementId, RoutineId, WorkoutId};
use product_gym::reads::last_time::LastSet;
use product_gym::workout::NotedWorkout;

use crate::device::Device;
use crate::gym::{GymAnswerOut, HeldGym, MovementOut, PlanLine};
use crate::turn::{FailureOut, TurnOut};
use crate::workout::{EpochOut, LoggedSetOut};

// What a person can weigh, for a form to say before it is handed back.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct BodyWeightLimits {
    pub least_kg: u32,
    pub most_kg: u32,
    pub decimals: u32,
}

#[uniffi::export]
pub fn body_weight_limits() -> BodyWeightLimits {
    BodyWeightLimits {
        least_kg: BodyWeight::MIN_KG as u32,
        most_kg: BodyWeight::MAX_KG as u32,
        decimals: 2,
    }
}

// A day goes either way as 2027-01-15. A zone is named as the phone names it.
#[uniffi::export]
impl Device {
    // What the log of a gym says, by the calendar of the zone. It takes as long as the log is long, so a screen asks once for a gym it shows.
    pub fn history(&self, gym: Arc<HeldGym>, zone: String) -> HistoryReadOut {
        let (history, turn) = self.0.history(&gym.0, &zone);

        HistoryReadOut {
            history: history.map(|history| Arc::new(HeldHistory(history))),
            turn: TurnOut::from(&turn),
        }
    }

    // In the place of what the day held before, if anything.
    pub fn save_weigh_in(
        &self,
        gym: Arc<HeldGym>,
        zone: String,
        day: String,
        kg: f64,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.save_weigh_in", || {
            let day = LocalDay::new(&day).ok()?;

            Some(self.0.save_weigh_in(&gym.0, &zone, day, kg))
        })
    }

    pub fn delete_weigh_in(&self, gym: Arc<HeldGym>, day: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.delete_weigh_in", || {
            let day = LocalDay::new(&day).ok()?;

            Some(self.0.delete_weigh_in(&gym.0, day))
        })
    }
}

// What the log says of the routines and the movements. Until all of it is here it says nothing.
#[uniffi::export]
impl HeldGym {
    // Of each movement that was ever lifted, all at once, since a list of movements names every one.
    pub fn last_sets(&self) -> Result<Vec<LastSetOut>, FailureOut> {
        FailureOut::or_read("gym.last_sets", || match self.0.shown().logbook() {
            Ok(logbook) => logbook.last_sets().iter().map(LastSetOut::from).collect(),
            Err(_) => Vec::new(),
        })
    }

    // The latest workouts of a routine that are over, the newest first.
    pub fn trainings(&self, routine: String) -> Result<Vec<TrainingOut>, FailureOut> {
        FailureOut::or_read("gym.trainings", || {
            let Ok(logbook) = self.0.shown().logbook() else {
                return Vec::new();
            };
            let Ok(routine) = RoutineId::new(&routine) else {
                return Vec::new();
            };

            logbook.trainings(&routine).into_iter().map(TrainingOut::from).collect()
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LastSet")]
pub struct LastSetOut {
    pub movement: String,
    pub load_kg: f64,
    pub reps: u32,
    // When its workout began.
    pub started_at_ms: i64,
}

impl From<&LastSet> for LastSetOut {
    fn from(last_set: &LastSet) -> Self {
        LastSetOut {
            movement: last_set.movement().as_str().to_owned(),
            load_kg: last_set.load().kg(),
            reps: last_set.reps().count(),
            started_at_ms: EpochOut::millis(last_set.at()),
        }
    }
}

// A workout of a routine, as the routine's own page counts it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Training")]
pub struct TrainingOut {
    pub workout: String,
    pub started_at_ms: i64,
    pub set_count: u32,
    pub movement_count: u32,
}

impl From<&NotedWorkout> for TrainingOut {
    fn from(noted: &NotedWorkout) -> Self {
        TrainingOut {
            workout: noted.id().as_str().to_owned(),
            started_at_ms: EpochOut::millis(noted.workout().started_at()),
            set_count: noted.sets().len() as u32,
            movement_count: noted.logged().movements().len() as u32,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HistoryRead")]
pub struct HistoryReadOut {
    // None where the log could not be read.
    pub history: Option<Arc<HeldHistory>>,
    pub turn: TurnOut,
}

// The workouts that are over and the weigh-ins of one gym, dated by the person's days. It never changes.
#[derive(uniffi::Object)]
pub struct HeldHistory(History);

#[uniffi::export]
impl HeldHistory {
    // The day it was read on.
    pub fn today(&self) -> Result<String, FailureOut> {
        FailureOut::or_read("gym.today", || self.0.today().text())
    }

    // Whether all that was ever logged is here.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.history_is_whole", || self.0.is_whole())
    }

    // So many pages of the log, from its newest workout on.
    pub fn log(&self, pages: u32) -> Result<LogPageOut, FailureOut> {
        FailureOut::or_read("gym.log", || {
            LogPageOut::from(&LogPage::new(&self.0, pages as usize))
        })
    }

    // None where it is open yet, or no longer there.
    pub fn workout(&self, id: String) -> Result<Option<FinishedWorkoutOut>, FailureOut> {
        FailureOut::or_read("gym.finished_workout", || {
            let id = WorkoutId::new(&id).ok()?;

            FinishedWorkout::new(&self.0, &id).as_ref().map(FinishedWorkoutOut::from)
        })
    }

    // None for what is no movement's id.
    pub fn record(
        &self,
        movement: String,
        window: ChartWindowIn,
    ) -> Result<Option<MovementRecordOut>, FailureOut> {
        FailureOut::or_read("gym.record", || {
            let movement = MovementId::new(&movement).ok()?;
            let record = MovementRecord::new(&self.0, &movement, ChartWindow::from(window));

            Some(MovementRecordOut::from(&record))
        })
    }

    pub fn bodyweight(&self, window: ChartWindowIn) -> Result<BodyweightOut, FailureOut> {
        FailureOut::or_read("gym.bodyweight", || {
            BodyweightOut::from(&Bodyweight::new(&self.0, ChartWindow::from(window)))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LogPage")]
pub struct LogPageOut {
    // Newest first, and so are the rows of each.
    pub days: Vec<LogDayOut>,
    pub has_older: bool,
    // How many workouts there are, for the end of a log that has more than one.
    pub total: Option<u32>,
}

impl From<&LogPage<'_>> for LogPageOut {
    fn from(page: &LogPage<'_>) -> Self {
        LogPageOut {
            days: page.days().iter().map(LogDayOut::from).collect(),
            has_older: page.has_older(),
            total: page.total().map(|total| total as u32),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LogDay")]
pub struct LogDayOut {
    pub day: String,
    pub rows: Vec<LogRowOut>,
}

impl From<&LogDay<'_>> for LogDayOut {
    fn from(day: &LogDay<'_>) -> Self {
        LogDayOut {
            day: day.day().text(),
            rows: day.rows().iter().map(LogRowOut::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LogRow")]
pub enum LogRowOut {
    Workout {
        workout: PastWorkoutOut,
        // Whether it set a new best that no row of its own tells of.
        is_best: bool,
    },
    // An estimate that no workout before had reached.
    Best {
        movement: String,
        workout: String,
        kg: f64,
    },
    // A month with a workout in every week of it.
    FullMonth {
        first_day: String,
    },
    Weight {
        weight: DayWeightOut,
    },
}

impl From<&LogRow<'_>> for LogRowOut {
    fn from(row: &LogRow<'_>) -> Self {
        match row {
            LogRow::Workout { past, is_best } => LogRowOut::Workout {
                workout: PastWorkoutOut::from(*past),
                is_best: *is_best,
            },
            LogRow::Moment(moment) => match moment.kind() {
                MomentKind::Best {
                    movement,
                    workout,
                    kg,
                } => LogRowOut::Best {
                    movement: movement.as_str().to_owned(),
                    workout: workout.as_str().to_owned(),
                    kg: *kg,
                },
                MomentKind::FullMonth(first) => LogRowOut::FullMonth {
                    first_day: first.text(),
                },
            },
            LogRow::Weight(weight) => LogRowOut::Weight {
                weight: DayWeightOut::from(*weight),
            },
        }
    }
}

// A workout that is over.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "PastWorkout")]
pub struct PastWorkoutOut {
    pub id: String,
    // None where it followed no routine and was given no name.
    pub name: Option<String>,
    pub day: String,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub minutes: u32,
    pub set_count: u32,
    // Whether something keeps it, or a set of it, from the person's account.
    pub is_unsent: bool,
}

impl From<&PastWorkout> for PastWorkoutOut {
    fn from(past: &PastWorkout) -> Self {
        PastWorkoutOut {
            id: past.id().as_str().to_owned(),
            name: past.noted().workout().shown_name().map(str::to_owned),
            day: past.day().text(),
            started_at_ms: EpochOut::millis(past.span().started_at()),
            finished_at_ms: EpochOut::millis(past.span().finished_at()),
            minutes: past.span().whole_minutes(),
            set_count: past.noted().sets().len() as u32,
            is_unsent: past.is_unsent(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "DayWeight")]
pub struct DayWeightOut {
    pub day: String,
    pub kg: f64,
    // None where it was said on a later day.
    pub at_ms: Option<i64>,
}

impl From<&DayWeight> for DayWeightOut {
    fn from(weight: &DayWeight) -> Self {
        DayWeightOut {
            day: weight.day().text(),
            kg: weight.weight().kg(),
            at_ms: weight.time().map(|at| at.millis()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "FinishedWorkout")]
pub struct FinishedWorkoutOut {
    pub workout: PastWorkoutOut,
    // None where a set of it cannot be weighed.
    pub volume_kg: Option<f64>,
    // Whether it ended for nobody had touched it for hours.
    pub closed_itself: bool,
    // In the order they were begun.
    pub movements: Vec<FinishedMovementOut>,
}

impl From<&FinishedWorkout<'_>> for FinishedWorkoutOut {
    fn from(finished: &FinishedWorkout<'_>) -> Self {
        FinishedWorkoutOut {
            workout: PastWorkoutOut::from(finished.past()),
            volume_kg: finished.volume_kg(),
            closed_itself: finished.closed_itself(),
            movements: finished.movements().iter().map(FinishedMovementOut::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "FinishedMovement")]
pub struct FinishedMovementOut {
    pub id: String,
    // None where the gym no longer has it.
    pub movement: Option<MovementOut>,
    pub planned: PlannedOut,
    pub sets: Vec<FinishedSetOut>,
}

impl From<&FinishedMovement> for FinishedMovementOut {
    fn from(finished: &FinishedMovement) -> Self {
        FinishedMovementOut {
            id: finished.id.as_str().to_owned(),
            movement: finished.movement.as_ref().map(MovementOut::from),
            planned: PlannedOut::from(&finished.planned),
            sets: finished.sets.iter().map(FinishedSetOut::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Planned")]
pub enum PlannedOut {
    // There was no plan, or none that a set could be held to.
    Untold,
    NotInPlan,
    Line { line: PlanLine },
}

impl From<&Planned> for PlannedOut {
    fn from(planned: &Planned) -> Self {
        match planned {
            Planned::Untold => PlannedOut::Untold,
            Planned::NotInPlan => PlannedOut::NotInPlan,
            Planned::Line(line) => PlannedOut::Line {
                line: PlanLine::from(line),
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "FinishedSet")]
pub struct FinishedSetOut {
    pub set: LoggedSetOut,
    // None where it was done as its plan asked, or none asked for it.
    pub off_plan: Option<OffPlanOut>,
}

impl From<&FinishedSet> for FinishedSetOut {
    fn from(finished: &FinishedSet) -> Self {
        FinishedSetOut {
            set: LoggedSetOut::from(&finished.noted),
            off_plan: finished.off_plan.as_ref().map(OffPlanOut::from),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "OffPlan")]
pub enum OffPlanOut {
    LoadOver { kg: f64 },
    LoadUnder { kg: f64 },
    RepsShort { reps: u32 },
}

impl From<&OffPlan> for OffPlanOut {
    fn from(off_plan: &OffPlan) -> Self {
        match off_plan {
            OffPlan::LoadOver { kg } => OffPlanOut::LoadOver { kg: *kg },
            OffPlan::LoadUnder { kg } => OffPlanOut::LoadUnder { kg: *kg },
            OffPlan::RepsShort { reps } => OffPlanOut::RepsShort { reps: *reps },
        }
    }
}

// The last twelve weeks of a movement or ninety days of a bodyweight, or everything there is.
#[derive(uniffi::Enum)]
#[uniffi(name = "ChartWindow")]
pub enum ChartWindowIn {
    Recent,
    All,
}

impl From<ChartWindowIn> for ChartWindow {
    fn from(window: ChartWindowIn) -> Self {
        match window {
            ChartWindowIn::Recent => ChartWindow::Recent,
            ChartWindowIn::All => ChartWindow::All,
        }
    }
}

// Numbers over time. A place is how far across the chart something stands, from 0 to 1.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Chart")]
pub struct ChartOut {
    // Oldest first.
    pub dots: Vec<ChartDotOut>,
    pub months: Vec<ChartMonthOut>,
    pub gaps: Vec<ChartGapOut>,
    // Its three lines.
    pub low_kg: f64,
    pub middle_kg: f64,
    pub high_kg: f64,
}

impl From<&Chart> for ChartOut {
    fn from(chart: &Chart) -> Self {
        let dots = chart.dots().iter().map(|dot| ChartDotOut {
            day: dot.day.text(),
            place: dot.place,
            kg: dot.kg,
        });
        let months = chart.months().iter().map(|month| ChartMonthOut {
            first_day: month.first.text(),
            place: month.place,
        });
        let gaps = chart.gaps().iter().map(|gap| ChartGapOut {
            after: gap.after.text(),
            before: gap.before.text(),
        });

        ChartOut {
            dots: dots.collect(),
            months: months.collect(),
            gaps: gaps.collect(),
            low_kg: chart.axis().low(),
            middle_kg: chart.axis().middle(),
            high_kg: chart.axis().high(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ChartDot")]
pub struct ChartDotOut {
    pub day: String,
    pub place: f64,
    pub kg: f64,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ChartMonth")]
pub struct ChartMonthOut {
    pub first_day: String,
    pub place: f64,
}

// The days of two dots that lie far apart.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ChartGap")]
pub struct ChartGapOut {
    pub after: String,
    pub before: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "MovementRecord")]
pub struct MovementRecordOut {
    // None where it was never lifted with a load.
    pub headline: Option<HeadlineOut>,
    // None where no workout that is over holds it.
    pub strength: Option<StrengthOut>,
    // The heaviest set, then each best that was passed since, newest first.
    pub rows: Vec<RecordRowOut>,
}

impl From<&MovementRecord> for MovementRecordOut {
    fn from(record: &MovementRecord) -> Self {
        MovementRecordOut {
            headline: record.headline().as_ref().map(HeadlineOut::from),
            strength: record.strength().map(StrengthOut::from),
            rows: record.rows().iter().map(RecordRowOut::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Headline")]
pub enum HeadlineOut {
    Estimated { set: DatedSetOut },
    // Of a movement that has no estimate.
    Heaviest { set: DatedSetOut },
}

impl From<&Headline> for HeadlineOut {
    fn from(headline: &Headline) -> Self {
        match headline {
            Headline::Estimated(set) => HeadlineOut::Estimated {
                set: DatedSetOut::from(set),
            },
            Headline::Heaviest(set) => HeadlineOut::Heaviest {
                set: DatedSetOut::from(set),
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "DatedSet")]
pub struct DatedSetOut {
    pub day: String,
    pub load_kg: f64,
    pub reps: u32,
    // None where the set is none that one is made from.
    pub estimate_kg: Option<f64>,
}

impl From<&DatedSet> for DatedSetOut {
    fn from(set: &DatedSet) -> Self {
        DatedSetOut {
            day: set.day.text(),
            load_kg: set.mark.load().kg(),
            reps: set.mark.reps().count(),
            estimate_kg: set.mark.stated_kg(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RecordRow")]
pub struct RecordRowOut {
    pub set: DatedSetOut,
    pub is_heaviest: bool,
}

impl From<&RecordRow> for RecordRowOut {
    fn from(row: &RecordRow) -> Self {
        RecordRowOut {
            set: DatedSetOut::from(&row.set),
            is_heaviest: row.is_heaviest,
        }
    }
}

// How a movement's estimate went within the window that was asked for.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Strength")]
pub struct StrengthOut {
    pub workout_count: u32,
    // Oldest first, one for each dot of the chart.
    pub estimates: Vec<EstimatedSetOut>,
    // None while there is too little to draw.
    pub chart: Option<ChartOut>,
    // The best of the window where neither the chart nor the headline tells of it.
    pub untold_best: Option<DatedSetOut>,
}

impl From<&Strength> for StrengthOut {
    fn from(strength: &Strength) -> Self {
        StrengthOut {
            workout_count: strength.workout_count() as u32,
            estimates: strength.estimates().iter().map(EstimatedSetOut::from).collect(),
            chart: strength.chart().map(ChartOut::from),
            untold_best: strength.untold_best().as_ref().map(DatedSetOut::from),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "EstimatedSet")]
pub struct EstimatedSetOut {
    pub workout: String,
    pub set: DatedSetOut,
    // Whether it is the best there ever was.
    pub is_best: bool,
}

impl From<&EstimatedSet> for EstimatedSetOut {
    fn from(estimate: &EstimatedSet) -> Self {
        EstimatedSetOut {
            workout: estimate.workout.as_str().to_owned(),
            set: DatedSetOut::from(&estimate.set),
            is_best: estimate.is_best,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Bodyweight")]
pub struct BodyweightOut {
    // None before the first weigh-in.
    pub latest: Option<DayWeightOut>,
    // Those before it, newest first.
    pub earlier: Vec<DayWeightOut>,
    // One dot a weigh-in, none where the window holds none.
    pub chart: Option<ChartOut>,
}

impl From<&Bodyweight<'_>> for BodyweightOut {
    fn from(bodyweight: &Bodyweight<'_>) -> Self {
        BodyweightOut {
            latest: bodyweight.latest().map(DayWeightOut::from),
            earlier: bodyweight.earlier().map(DayWeightOut::from).collect(),
            chart: bodyweight.chart().map(ChartOut::from),
        }
    }
}
