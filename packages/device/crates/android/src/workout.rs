use std::sync::Arc;

use device_app::turn::Turn;
use device_app::workout::Seen;
use device_gym::workout::edit::WorkoutEdit;
use device_gym::workout::open::{OpenWorkout, WorkoutMovement};
use device_gym::workout::receipt::{Beside, LineRevision, ReceiptMovement, WorkoutReceipt};
use device_kit::acts::Held;
use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{LoadUnit, Movement};
use product_gym::plan::{Plan, PlanEntry, Targets};
use product_gym::proposal::{LineChange, WorkoutProposal};
use product_gym::reads::last_time::LastTime;
use product_gym::reads::plan_changes::PlanOffer;
use product_gym::reads::prefill::Prefill;
use product_gym::reads::progress::Mark;
use product_gym::reads::review::{PersonalRecord, RecordKind};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps, RestSeconds};
use product_gym::workout::NotedSet;

use crate::device::Device;
use crate::gym::{GymAnswerOut, HeldProgram, MovementOut, PlanLine, PlanSet};
use crate::turn::{FailureOut, TurnOut};

// What a workout may hold beside what a routine may, for a form to say before it is handed back.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct WorkoutLimits {
    pub reps: u32,
    pub note_bytes: u32,
    pub lines: u32,
    pub shortest_rest_seconds: u32,
    pub longest_rest_seconds: u32,
}

#[uniffi::export]
pub fn workout_limits() -> WorkoutLimits {
    WorkoutLimits {
        reps: *Reps::RANGE.end(),
        note_bytes: *NotedSet::NOTE_BYTES.end() as u32,
        lines: *WorkoutProposal::LINES.end() as u32,
        shortest_rest_seconds: *RestSeconds::RANGE.start(),
        longest_rest_seconds: *RestSeconds::RANGE.end(),
    }
}

// An act is asked with the workout or the receipt its screen shows, and a start with the program its routine was picked from.
#[uniffi::export]
impl Device {
    pub fn workout(&self) -> WorkoutReadOut {
        let (seen, turn) = self.0.open_workout();

        WorkoutReadOut::new(seen, &turn)
    }

    // How a workout that is over went.
    pub fn receipt(&self, workout: String) -> ReceiptReadOut {
        let Ok(id) = WorkoutId::new(&workout) else {
            return ReceiptReadOut::new(Seen::Nothing, &Turn::default());
        };
        let (seen, turn) = self.0.receipt(&id);

        ReceiptReadOut::new(seen, &turn)
    }

    // After a routine, or with nothing planned where none is named.
    pub fn start_workout(
        &self,
        program: Arc<HeldProgram>,
        routine: Option<String>,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.start_workout", || {
            let routine = match routine {
                Some(id) => Some(RoutineId::new(&id).ok()?),
                None => None,
            };

            Some(self.0.start_workout(program.held(), routine))
        })
    }

    // At the moment of the call. Its id is made with it, so a set whose end is not known is read again and never logged again unseen.
    pub fn log_set(
        &self,
        workout: Arc<HeldWorkout>,
        movement: String,
        load_kg: f64,
        reps: u32,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.log_set", || {
            let movement = MovementId::new(&movement).ok()?;
            let load = HeldLoad::new(load_kg).ok()?;

            Some(self.0.log_set(&workout.0, movement, load, i64::from(reps)))
        })
    }

    // The set as its form was left, its changes and what was left alone.
    pub fn correct_set(
        &self,
        workout: Arc<HeldWorkout>,
        set: String,
        load_kg: f64,
        reps: u32,
        note: String,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.correct_set", || {
            let id = SetId::new(&set).ok()?;
            let load = HeldLoad::new(load_kg).ok()?;

            Some(self.0.correct_set(&workout.0, id, load, i64::from(reps), &note))
        })
    }

    pub fn delete_set(&self, workout: Arc<HeldWorkout>, set: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.delete_set", || {
            let id = SetId::new(&set).ok()?;

            Some(self.0.delete_set(&workout.0, id))
        })
    }

    pub fn edit_workout(&self, workout: Arc<HeldWorkout>, edit: WorkoutEditIn) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.edit_workout", || {
            Some(self.0.edit_workout(&workout.0, edit.edit()?))
        })
    }

    // The rest of every movement that has none of its own, none for not at all.
    pub fn set_rest(&self, workout: Arc<HeldWorkout>, seconds: Option<u32>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.set_rest", || {
            let rest = match seconds {
                Some(seconds) => Some(RestSeconds::new(i64::from(seconds)).ok()?),
                None => None,
            };

            Some(self.0.set_rest(&workout.0, rest))
        })
    }

    pub fn finish_workout(&self, workout: Arc<HeldWorkout>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.finish_workout", || {
            Some(self.0.finish_workout(&workout.0))
        })
    }

    // With everything logged in it.
    pub fn discard_workout(&self, workout: Arc<HeldWorkout>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.discard_workout", || {
            Some(self.0.discard_workout(&workout.0))
        })
    }

    pub fn discard_ended_workout(&self, receipt: Arc<HeldReceipt>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.discard_ended", || {
            Some(self.0.discard_ended(&receipt.0))
        })
    }

    // The plan the workout ended with becomes its routine's.
    pub fn keep_plan(&self, receipt: Arc<HeldReceipt>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.keep_plan", || Some(self.0.keep_plan(&receipt.0)))
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "WorkoutRead")]
pub struct WorkoutReadOut {
    pub state: WorkoutStateOut,
    pub turn: TurnOut,
}

impl WorkoutReadOut {
    fn new(seen: Seen<OpenWorkout>, turn: &Turn) -> WorkoutReadOut {
        let state = match seen {
            Seen::Here(open) => WorkoutStateOut::Open {
                workout: Arc::new(HeldWorkout(open)),
            },
            Seen::Nothing => WorkoutStateOut::NoneOpen,
            Seen::NotRead => WorkoutStateOut::NotRead,
        };

        WorkoutReadOut {
            state,
            turn: TurnOut::from(turn),
        }
    }
}

// Whether a person is in a workout. That the gym could not be read says neither.
#[derive(uniffi::Enum)]
#[uniffi(name = "WorkoutState")]
pub enum WorkoutStateOut {
    Open { workout: Arc<HeldWorkout> },
    NoneOpen,
    NotRead,
}

#[derive(uniffi::Record)]
#[uniffi(name = "ReceiptRead")]
pub struct ReceiptReadOut {
    pub state: ReceiptStateOut,
    pub turn: TurnOut,
}

impl ReceiptReadOut {
    fn new(seen: Seen<WorkoutReceipt>, turn: &Turn) -> ReceiptReadOut {
        let state = match seen {
            Seen::Here(receipt) => ReceiptStateOut::Ended {
                receipt: Arc::new(HeldReceipt(receipt)),
            },
            Seen::Nothing => ReceiptStateOut::NoneEnded,
            Seen::NotRead => ReceiptStateOut::NotRead,
        };

        ReceiptReadOut {
            state,
            turn: TurnOut::from(turn),
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "ReceiptState")]
pub enum ReceiptStateOut {
    Ended { receipt: Arc<HeldReceipt> },
    // It is still open, or there is no such workout.
    NoneEnded,
    NotRead,
}

// The open workout as it stood at one moment. It never changes: after a change another one is read.
#[derive(uniffi::Object)]
pub struct HeldWorkout(Held<OpenWorkout>);

#[uniffi::export]
impl HeldWorkout {
    pub fn rack(&self) -> Result<RackOut, FailureOut> {
        FailureOut::or_read("gym.rack", || RackOut::from(self.0.shown()))
    }

    // Whether the rest before the next set is over at a moment, none where nobody rests or no rest was set.
    pub fn is_rested(&self, at_ms: i64) -> Result<Option<bool>, FailureOut> {
        FailureOut::or_read("gym.is_rested", || {
            let at = EpochMillis::new(u64::try_from(at_ms).unwrap_or_default());

            self.0.shown().is_rested(at)
        })
    }
}

// A workout that is over as it stood at one moment.
#[derive(uniffi::Object)]
pub struct HeldReceipt(Held<WorkoutReceipt>);

#[uniffi::export]
impl HeldReceipt {
    pub fn receipt(&self) -> Result<ReceiptOut, FailureOut> {
        FailureOut::or_read("gym.receipt_shown", || ReceiptOut::from(self.0.shown()))
    }
}

// An instant as Kotlin counts it.
struct EpochOut;

impl EpochOut {
    fn millis(at: EpochMillis) -> i64 {
        i64::try_from(at.millis()).unwrap_or(i64::MAX)
    }
}

// Everything the rack and the list of the workout show.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Rack")]
pub struct RackOut {
    pub workout: String,
    // The routine it follows, by the name it had as the workout began. None where it follows none.
    pub routine_name: Option<String>,
    pub started_at_ms: i64,
    // When it ends by itself, if nothing more is logged.
    pub closes_at_ms: i64,
    // In the order the person goes through them.
    pub movements: Vec<RackMovementOut>,
    // The one they are at, by its id. None while there is none.
    pub selected: Option<String>,
    // When the last set was logged, none before the first.
    pub resting_since_ms: Option<i64>,
    // The rest of a movement that has none of its own.
    pub usual_rest_seconds: Option<u32>,
}

impl From<&OpenWorkout> for RackOut {
    fn from(open: &OpenWorkout) -> Self {
        RackOut {
            workout: open.id().as_str().to_owned(),
            routine_name: open.plan().map(Plan::routine_name).map(str::to_owned),
            started_at_ms: EpochOut::millis(open.workout().started_at()),
            closes_at_ms: EpochOut::millis(open.closes_at()),
            movements: open.movements().iter().map(RackMovementOut::from).collect(),
            selected: open.selected().map(|id| id.as_str().to_owned()),
            resting_since_ms: open.resting_since().map(EpochOut::millis),
            usual_rest_seconds: open.preferred_rest().map(RestSeconds::count),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RackMovement")]
pub struct RackMovementOut {
    pub id: String,
    // None where the gym no longer has it.
    pub movement: Option<MovementOut>,
    // What the plan asks of it, none where it does not.
    pub planned: Option<PlanLine>,
    // In the order they were logged.
    pub sets: Vec<LoggedSetOut>,
    // None the first time.
    pub last_time: Option<LastTimeOut>,
    // What the next set starts from.
    pub next: NextSetOut,
    // The loads of the sets the plan still asks for, the next one first.
    pub expected_loads_kg: Vec<f64>,
    // Its own rest or the usual one, none where neither is set.
    pub rest_seconds: Option<u32>,
    // Whether its load may be below zero.
    pub takes_assistance: bool,
    pub load_unit: LoadUnitOut,
    // How far the ladder goes at a step.
    pub step_kg: Option<f64>,
}

impl From<&WorkoutMovement> for RackMovementOut {
    fn from(movement: &WorkoutMovement) -> Self {
        let held = movement.movement();
        let unit = held.map_or(LoadUnit::Plain, |held| held.loading().unit());

        RackMovementOut {
            id: movement.id().as_str().to_owned(),
            movement: held.map(MovementOut::from),
            planned: movement.line().map(PlanLine::from),
            sets: movement.sets().iter().map(LoggedSetOut::from).collect(),
            last_time: movement.last_time().map(LastTimeOut::from),
            next: NextSetOut::from(&movement.prefill()),
            expected_loads_kg: movement.expected_loads().into_iter().map(HeldLoad::kg).collect(),
            rest_seconds: movement.rest().map(RestSeconds::count),
            takes_assistance: movement.takes_assistance(),
            load_unit: LoadUnitOut::from(unit),
            step_kg: held.map(Movement::step).map(|step| step.kg()),
        }
    }
}

// What a load is counted of: each dumbbell, the whole bar, what is added to the body, or nothing to say.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LoadUnit")]
pub enum LoadUnitOut {
    Each,
    Total,
    Added,
    Plain,
}

impl From<LoadUnit> for LoadUnitOut {
    fn from(unit: LoadUnit) -> Self {
        match unit {
            LoadUnit::Each => LoadUnitOut::Each,
            LoadUnit::Total => LoadUnitOut::Total,
            LoadUnit::Added => LoadUnitOut::Added,
            LoadUnit::Plain => LoadUnitOut::Plain,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LoggedSet")]
pub struct LoggedSetOut {
    pub id: String,
    pub load_kg: f64,
    pub reps: u32,
    pub note: String,
    pub completed_at_ms: i64,
}

impl From<&NotedSet> for LoggedSetOut {
    fn from(noted: &NotedSet) -> Self {
        LoggedSetOut {
            id: noted.set().id().as_str().to_owned(),
            load_kg: noted.set().load().kg(),
            reps: noted.set().reps().count(),
            note: noted.note().to_owned(),
            completed_at_ms: EpochOut::millis(noted.set().completed_at()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LastTime")]
pub struct LastTimeOut {
    pub started_at_ms: i64,
    pub routine_name: Option<String>,
    pub sets: Vec<LoggedSetOut>,
}

impl From<&LastTime> for LastTimeOut {
    fn from(last_time: &LastTime) -> Self {
        LastTimeOut {
            started_at_ms: EpochOut::millis(last_time.workout().started_at()),
            routine_name: last_time.workout().shown_name().map(str::to_owned),
            sets: last_time.sets().iter().map(LoggedSetOut::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NextSet")]
pub struct NextSetOut {
    pub load_kg: f64,
    pub reps: u32,
}

impl From<&Prefill> for NextSetOut {
    fn from(prefill: &Prefill) -> Self {
        NextSetOut {
            load_kg: prefill.load().kg(),
            reps: prefill.reps().count(),
        }
    }
}

// What a person changes of the workout they are in, each by its movement.
#[derive(uniffi::Enum)]
#[uniffi(name = "WorkoutEdit")]
pub enum WorkoutEditIn {
    // Every set the movement asks from now on. With none its sets are left to the lifter.
    SetTargets {
        movement: String,
        sets: Vec<PlanSet>,
    },
    // None gives it back to the usual rest.
    SetRest {
        movement: String,
        seconds: Option<u32>,
    },
    Swap {
        movement: String,
        with: String,
    },
    Add {
        movement: String,
    },
    Remove {
        movement: String,
    },
    // Every movement of the workout, in the order they now stand.
    Reorder {
        movements: Vec<String>,
    },
    // The movement the person goes to.
    Select {
        movement: String,
    },
}

impl WorkoutEditIn {
    fn edit(self) -> Option<WorkoutEdit> {
        let id = |id: &String| MovementId::new(id).ok();

        Some(match self {
            WorkoutEditIn::SetTargets { movement, sets } => WorkoutEdit::SetTargets {
                movement: id(&movement)?,
                sets: sets.iter().map(PlanSet::target).collect::<Option<_>>()?,
            },
            WorkoutEditIn::SetRest { movement, seconds } => WorkoutEdit::SetRest {
                movement: id(&movement)?,
                rest: match seconds {
                    Some(seconds) => Some(RestSeconds::new(i64::from(seconds)).ok()?),
                    None => None,
                },
            },
            WorkoutEditIn::Swap { movement, with } => WorkoutEdit::Swap {
                movement: id(&movement)?,
                with: id(&with)?,
            },
            WorkoutEditIn::Add { movement } => WorkoutEdit::Add(id(&movement)?),
            WorkoutEditIn::Remove { movement } => WorkoutEdit::Remove(id(&movement)?),
            WorkoutEditIn::Reorder { movements } => {
                WorkoutEdit::Reorder(movements.iter().map(id).collect::<Option<_>>()?)
            }
            WorkoutEditIn::Select { movement } => WorkoutEdit::Select(id(&movement)?),
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Receipt")]
pub struct ReceiptOut {
    pub workout: String,
    // Its routine's name as it stands, or as it stood where the routine is gone. None where it followed none.
    pub routine_name: Option<String>,
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
    pub set_count: u32,
    // None where a set of it cannot be weighed.
    pub volume_kg: Option<f64>,
    // Too short to say a record or a comparison of.
    pub is_slight: bool,
    pub record: Option<PersonalRecordOut>,
    // The lifted ones in the order they were begun, then the planned ones never begun, then the ones taken out.
    pub movements: Vec<ReceiptMovementOut>,
    // How many changes its plan ended with.
    pub change_count: u32,
    pub offer: PlanOfferOut,
}

impl From<&WorkoutReceipt> for ReceiptOut {
    fn from(receipt: &WorkoutReceipt) -> Self {
        let workout = receipt.workout();
        let review = receipt.review();
        let length = i64::try_from(review.length().as_millis()).unwrap_or(i64::MAX);
        let started_at_ms = EpochOut::millis(workout.started_at());
        let changes = receipt.changes();

        ReceiptOut {
            workout: workout.id().as_str().to_owned(),
            routine_name: receipt.routine_name().map(str::to_owned),
            started_at_ms,
            ended_at_ms: started_at_ms.saturating_add(length),
            set_count: review.set_count() as u32,
            volume_kg: receipt.volume_kg(),
            is_slight: review.is_slight(),
            record: review.record().map(PersonalRecordOut::from),
            movements: receipt.movements().iter().map(ReceiptMovementOut::from).collect(),
            change_count: changes.map_or(0, |changes| changes.change_count()),
            offer: changes.map_or(PlanOfferOut::Nothing, |changes| {
                PlanOfferOut::from(changes.offer())
            }),
        }
    }
}

// Whether the plan of the workout can become its routine's.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "PlanOffer")]
pub enum PlanOfferOut {
    Save,
    // The routine was changed since the workout began.
    RoutineChanged,
    Nothing,
}

impl From<PlanOffer> for PlanOfferOut {
    fn from(offer: PlanOffer) -> Self {
        match offer {
            PlanOffer::Save => PlanOfferOut::Save,
            PlanOffer::RoutineChanged => PlanOfferOut::RoutineChanged,
            PlanOffer::Nothing => PlanOfferOut::Nothing,
        }
    }
}

// The best a workout did past what stood before it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "PersonalRecord")]
pub struct PersonalRecordOut {
    pub movement: String,
    pub kind: RecordKindOut,
    pub mark: MarkOut,
    pub previous: MarkOut,
}

impl From<&PersonalRecord> for PersonalRecordOut {
    fn from(record: &PersonalRecord) -> Self {
        PersonalRecordOut {
            movement: record.movement().as_str().to_owned(),
            kind: RecordKindOut::from(record.kind()),
            mark: MarkOut::from(&record.mark()),
            previous: MarkOut::from(&record.previous()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RecordKind")]
pub enum RecordKindOut {
    Estimate,
    Heaviest,
    RepsAtLoad,
}

impl From<RecordKind> for RecordKindOut {
    fn from(kind: RecordKind) -> Self {
        match kind {
            RecordKind::Estimate => RecordKindOut::Estimate,
            RecordKind::Heaviest => RecordKindOut::Heaviest,
            RecordKind::RepsAtLoad => RecordKindOut::RepsAtLoad,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Mark")]
pub struct MarkOut {
    pub at_ms: i64,
    pub load_kg: f64,
    pub reps: u32,
    // The load of one rep, none where the set says none.
    pub estimate_kg: Option<f64>,
}

impl From<&Mark> for MarkOut {
    fn from(mark: &Mark) -> Self {
        MarkOut {
            at_ms: EpochOut::millis(mark.at()),
            load_kg: mark.load().kg(),
            reps: mark.reps().count(),
            estimate_kg: mark.stated_kg(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ReceiptMovement")]
pub struct ReceiptMovementOut {
    pub id: String,
    // None where the gym no longer has it.
    pub movement: Option<MovementOut>,
    // None of them where it was planned and never begun, or taken out.
    pub sets: Vec<LoggedSetOut>,
    pub revisions: Vec<LineRevisionOut>,
    pub beside: Option<BesideOut>,
}

impl From<&ReceiptMovement> for ReceiptMovementOut {
    fn from(movement: &ReceiptMovement) -> Self {
        ReceiptMovementOut {
            id: movement.id().as_str().to_owned(),
            movement: movement.movement().map(MovementOut::from),
            sets: movement.sets().iter().map(LoggedSetOut::from).collect(),
            revisions: movement.revisions().iter().map(LineRevisionOut::from).collect(),
            beside: movement.beside().map(BesideOut::from),
        }
    }
}

// What became of the movement's line in the plan. A line that was added has nothing before, one that was removed nothing after.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LineRevision")]
pub struct LineRevisionOut {
    pub change: LineChangeOut,
    pub is_moved: bool,
    pub before: Option<PlanLine>,
    pub after: Option<PlanLine>,
}

impl From<&LineRevision> for LineRevisionOut {
    fn from(revision: &LineRevision) -> Self {
        let line = revision.line();
        let entry = |targets: Option<&Targets>| {
            let targets = targets?.clone();
            Some(PlanLine::from(&PlanEntry::new(
                line.movement().clone(),
                targets,
            )))
        };

        LineRevisionOut {
            change: LineChangeOut::from(line.change()),
            is_moved: revision.is_moved(),
            before: entry(line.before()),
            after: entry(line.after()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LineChange")]
pub enum LineChangeOut {
    // Only its place is another.
    Kept,
    Added,
    Removed,
    Retargeted,
}

impl From<LineChange> for LineChangeOut {
    fn from(change: LineChange) -> Self {
        match change {
            LineChange::Kept => LineChangeOut::Kept,
            LineChange::Added => LineChangeOut::Added,
            LineChange::Removed => LineChangeOut::Removed,
            LineChange::Retargeted => LineChangeOut::Retargeted,
        }
    }
}

// What a movement is told beside: the plan it fell short of, or the last time where no plan asked for sets.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Beside")]
pub enum BesideOut {
    Planned { line: PlanLine },
    LastTime { sets: u32, reps: u32, load_kg: f64 },
}

impl From<Beside<'_>> for BesideOut {
    fn from(beside: Beside<'_>) -> Self {
        match beside {
            Beside::Planned(line) => BesideOut::Planned {
                line: PlanLine::from(line),
            },
            Beside::LastTime(top) => BesideOut::LastTime {
                sets: top.count() as u32,
                reps: top.reps().count(),
                load_kg: top.load().kg(),
            },
        }
    }
}
