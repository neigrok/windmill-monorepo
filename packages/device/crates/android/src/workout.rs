use std::sync::Arc;

use device_account::workout_notice::WorkoutNotice;
use device_app::turn::Turn;
use device_gym::errors::{Refused, Unreadable};
use device_gym::workout::edit::WorkoutEdit;
use device_gym::workout::open::{Aim, OpenWorkout, SetAhead, WorkoutMovement};
use device_gym::workout::rack_set::RackSet;
use device_gym::workout::receipt::{Beside, LineRevision, ReceiptMovement, WorkoutReceipt};
use device_gym::workout::sets::{NewSet, SetValues};
use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::ladder::{LoadLadder, LoadStep};
use product_gym::plan::{Plan, SetTarget};
use product_gym::reads::plan_changes::PlanOffer;
use product_gym::reads::progress::Mark;
use product_gym::reads::review::{PersonalRecord, RecordKind};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps, RestSeconds, TargetReps};
use product_gym::workout::NotedSet;

use crate::device::Device;
use crate::gym::{GymAnswerOut, HeldGym, MadeMovementIn, MovementOut, PlanLine, PlanSet};
use crate::turn::{FailureOut, TurnOut};

// What a set may hold, for a form to say before it is handed back.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct SetLimits {
    pub reps: u32,
    pub note_bytes: u32,
}

#[uniffi::export]
pub fn set_limits() -> SetLimits {
    SetLimits {
        reps: *Reps::RANGE.end(),
        note_bytes: *NotedSet::NOTE_BYTES.end() as u32,
    }
}

// The keys beside a load, from the most taken off to the most put on. None for what is no load.
#[uniffi::export]
pub fn load_steps(from_kg: f64) -> Result<Vec<LoadStepOut>, FailureOut> {
    FailureOut::or_read("gym.load_steps", || {
        let ladder = HeldLoad::new(from_kg).map(LoadLadder::new);
        let steps = ladder.map(|ladder| ladder.steps().to_vec()).unwrap_or_default();

        steps.iter().map(LoadStepOut::from).collect()
    })
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LoadStep")]
pub struct LoadStepOut {
    pub by_kg: f64,
    pub to_kg: f64,
}

impl From<&LoadStep> for LoadStepOut {
    fn from(step: &LoadStep) -> Self {
        LoadStepOut {
            by_kg: step.by_kg(),
            to_kg: step.to().kg(),
        }
    }
}

// An act is asked with the gym its screen shows, and names the workout it is meant for.
#[uniffi::export]
impl Device {
    // The time that the instants of a workout are measured by. It asks no store, so a screen may ask it at every beat.
    pub fn now_ms(&self) -> Result<i64, FailureOut> {
        FailureOut::or_read("device.now", || EpochOut::millis(self.0.now()))
    }

    // How a workout that is over went.
    pub fn receipt(&self, workout: String) -> ReceiptReadOut {
        let Ok(id) = WorkoutId::new(&workout) else {
            return ReceiptReadOut {
                state: ReceiptStateOut::NoneEnded,
                turn: TurnOut::from(&Turn::default()),
            };
        };
        let (receipt, turn) = self.0.receipt(&id);

        let state = match receipt {
            Some(Some(receipt)) => ReceiptStateOut::Ended {
                receipt: ReceiptOut::from(&receipt),
            },
            Some(None) => ReceiptStateOut::NoneEnded,
            None => ReceiptStateOut::NotRead,
        };
        ReceiptReadOut {
            state,
            turn: TurnOut::from(&turn),
        }
    }

    // After a routine, or with nothing planned where none is named.
    pub fn start_workout(&self, gym: Arc<HeldGym>, routine: Option<String>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.start_workout", || {
            let routine = match routine {
                Some(id) => Some(RoutineId::new(&id).ok()?),
                None => None,
            };

            Some(self.0.start_workout(&gym.0, routine))
        })
    }

    // The set is the one that was shown. With `moves_on`, for where the rack is not in sight, a movement that is done leads to the next.
    pub fn log_set(
        &self,
        gym: Arc<HeldGym>,
        workout: String,
        set: RackSetIn,
        moves_on: bool,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.log_set", || {
            let workout = WorkoutId::new(&workout).ok()?;
            let set = set.set()?.map(|set| match moves_on {
                true => NewSet::new(set).moving_on(),
                false => NewSet::new(set),
            });

            Some(self.0.log_set(&gym.0, workout, set))
        })
    }

    // The set as its form was opened, and as the person left it.
    pub fn correct_set(
        &self,
        gym: Arc<HeldGym>,
        workout: String,
        set: String,
        opened: SetValuesIn,
        left: SetValuesIn,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.correct_set", || {
            let workout = WorkoutId::new(&workout).ok()?;
            let id = SetId::new(&set).ok()?;
            let opened = opened.values()?.ok()?;

            Some(self.0.correct_set(&gym.0, workout, id, opened, left.values()?))
        })
    }

    pub fn delete_set(&self, gym: Arc<HeldGym>, workout: String, set: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.delete_set", || {
            let workout = WorkoutId::new(&workout).ok()?;
            let id = SetId::new(&set).ok()?;

            Some(self.0.delete_set(&gym.0, workout, id))
        })
    }

    // With the movement that is made for it, where it brings in a new one: both are kept, or neither.
    pub fn edit_workout(
        &self,
        gym: Arc<HeldGym>,
        workout: String,
        edit: WorkoutEditIn,
        made: Option<MadeMovementIn>,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.edit_workout", || {
            let workout = WorkoutId::new(&workout).ok()?;
            let made = match made {
                Some(made) => Some(made.made()?),
                None => None,
            };

            Some(self.0.edit_workout(&gym.0, workout, edit.edit()?, made))
        })
    }

    // The rest of every movement that has none of its own, none for not at all.
    pub fn set_rest(&self, gym: Arc<HeldGym>, seconds: Option<u32>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.set_rest", || {
            let rest = match seconds {
                Some(seconds) => Some(RestSeconds::new(i64::from(seconds)).ok()?),
                None => None,
            };

            Some(self.0.set_rest(&gym.0, rest))
        })
    }

    pub fn finish_workout(&self, gym: Arc<HeldGym>, workout: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.finish_workout", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.finish_workout(&gym.0, workout))
        })
    }

    // With everything logged in it, whether it is open or over.
    pub fn discard_workout(&self, gym: Arc<HeldGym>, workout: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.discard_workout", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.discard_workout(&gym.0, workout))
        })
    }

    pub fn workout_notice(&self) -> WorkoutNoticeReadOut {
        let (notice, turn) = self.0.workout_notice();

        WorkoutNoticeReadOut {
            notice: Arc::new(HeldNotice(notice)),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn keep_workout_notice(&self, notice: Arc<HeldNotice>) -> TurnOut {
        TurnOut::from(&self.0.keep_workout_notice(&notice.0))
    }

    // The plan a workout ended with becomes its routine's.
    pub fn keep_plan(&self, gym: Arc<HeldGym>, workout: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.keep_plan", || {
            let workout = WorkoutId::new(&workout).ok()?;

            Some(self.0.keep_plan(&gym.0, workout))
        })
    }
}

// The set that waits, as its person sees or changed it.
#[derive(uniffi::Record)]
#[uniffi(name = "RackSet")]
pub struct RackSetIn {
    pub movement: String,
    // Counted from one.
    pub number: u32,
    pub load_kg: f64,
    pub reps: u32,
}

impl RackSetIn {
    // None where no rack shows such a set, and a refusal where a person typed what cannot be.
    fn set(&self) -> Option<Result<RackSet, Refused>> {
        let movement = MovementId::new(&self.movement).ok()?;
        let load = HeldLoad::new(self.load_kg).ok()?;
        let reps = i64::from(self.reps);

        Some(RackSet::typed(movement, self.number as usize, load, reps))
    }
}

// What the form of a set shows and changes.
#[derive(uniffi::Record)]
#[uniffi(name = "SetValues")]
pub struct SetValuesIn {
    pub load_kg: f64,
    pub reps: u32,
    pub note: String,
}

impl SetValuesIn {
    // None of a load that is no number, which no form can give.
    pub fn values(&self) -> Option<Result<SetValues, Refused>> {
        let load = HeldLoad::new(self.load_kg).ok()?;

        Some(SetValues::new(load, i64::from(self.reps), &self.note))
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "WorkoutNoticeRead")]
pub struct WorkoutNoticeReadOut {
    pub notice: Arc<HeldNotice>,
    pub turn: TurnOut,
}

// The notification of a workout, as its person has it on this phone. It never changes: each step makes another one, to be kept.
#[derive(uniffi::Object)]
pub struct HeldNotice(WorkoutNotice);

#[uniffi::export]
impl HeldNotice {
    // Whether the person is to be asked for it in this workout.
    pub fn asks_in(&self, workout: String) -> Result<bool, FailureOut> {
        FailureOut::or_read("phone.notice_asks", || self.0.asks_in(&workout))
    }

    // Whether they have swiped it away in this workout.
    pub fn is_off_in(&self, workout: String) -> Result<bool, FailureOut> {
        FailureOut::or_read("phone.notice_is_off", || self.0.is_off_in(&workout))
    }

    pub fn asking_in(&self, workout: String) -> Result<Arc<HeldNotice>, FailureOut> {
        self.after("phone.notice_asking", |notice| notice.asking_in(&workout))
    }

    pub fn answered(&self) -> Result<Arc<HeldNotice>, FailureOut> {
        self.after("phone.notice_answered", WorkoutNotice::answered)
    }

    pub fn switched_off_in(&self, workout: String) -> Result<Arc<HeldNotice>, FailureOut> {
        self.after("phone.notice_off", |notice| {
            notice.switched_off_in(&workout)
        })
    }

    pub fn switched_on(&self) -> Result<Arc<HeldNotice>, FailureOut> {
        self.after("phone.notice_on", WorkoutNotice::switched_on)
    }
}

impl HeldNotice {
    fn after(
        &self,
        call: &'static str,
        step: impl FnOnce(WorkoutNotice) -> WorkoutNotice,
    ) -> Result<Arc<HeldNotice>, FailureOut> {
        FailureOut::or_read(call, || Arc::new(HeldNotice(step(self.0.clone()))))
    }
}

// Whether a person is in a workout. That it could not be read says neither.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "WorkoutState")]
pub enum WorkoutStateOut {
    Open { rack: RackOut },
    NoneOpen,
    NotRead,
}

impl From<Result<Option<&OpenWorkout>, Unreadable>> for WorkoutStateOut {
    fn from(workout: Result<Option<&OpenWorkout>, Unreadable>) -> Self {
        match workout {
            Ok(Some(open)) => WorkoutStateOut::Open {
                rack: RackOut::from(open),
            },
            Ok(None) => WorkoutStateOut::NoneOpen,
            Err(_) => WorkoutStateOut::NotRead,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "ReceiptRead")]
pub struct ReceiptReadOut {
    pub state: ReceiptStateOut,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "ReceiptState")]
pub enum ReceiptStateOut {
    Ended { receipt: ReceiptOut },
    // It is still open, or there is no such workout.
    NoneEnded,
    NotRead,
}

// An instant as Kotlin counts it.
pub(crate) struct EpochOut;

impl EpochOut {
    pub(crate) fn millis(at: EpochMillis) -> i64 {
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
    // When the last set was logged, none before the first.
    pub resting_since_ms: Option<i64>,
    // When it closes by itself, unless something is done in it before.
    pub closes_at_ms: i64,
    // In the order the person goes through them.
    pub movements: Vec<RackMovementOut>,
    // The one they are at, by its id. None while there is none.
    pub selected: Option<String>,
    // Whether they have put it out of their sight.
    pub is_hidden: bool,
    // The ids of the sets that something keeps on this phone.
    pub unsent_sets: Vec<String>,
}

impl From<&OpenWorkout> for RackOut {
    fn from(open: &OpenWorkout) -> Self {
        RackOut {
            workout: open.id().as_str().to_owned(),
            routine_name: open.plan().map(Plan::routine_name).map(str::to_owned),
            started_at_ms: EpochOut::millis(open.workout().started_at()),
            resting_since_ms: open.resting_since().map(EpochOut::millis),
            closes_at_ms: EpochOut::millis(open.closes_at()),
            movements: open.movements().iter().map(RackMovementOut::from).collect(),
            selected: open.selected().map(|id| id.as_str().to_owned()),
            is_hidden: open.is_hidden(),
            unsent_sets: open.unsent_sets().into_iter().map(|id| id.as_str().to_owned()).collect(),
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
    // The sets still to lift, the one that waits first. There is always one.
    pub ahead: Vec<SetAheadOut>,
    // None where its sets are left to the lifter.
    pub planned_sets: Option<u32>,
    pub is_done: bool,
    // What the next set starts from: as the person has changed it, or as the plan and the last time say.
    pub next: NextSetOut,
    // Its own rest or the usual one, none where neither is set.
    pub rest_seconds: Option<u32>,
    // Whether its line may still be changed, swapped or taken out.
    pub may_change: bool,
}

impl From<&WorkoutMovement> for RackMovementOut {
    fn from(movement: &WorkoutMovement) -> Self {
        RackMovementOut {
            id: movement.id().as_str().to_owned(),
            movement: movement.movement().map(MovementOut::from),
            planned: movement.line().map(PlanLine::from),
            sets: movement.sets().iter().map(LoggedSetOut::from).collect(),
            ahead: movement.ahead().iter().map(SetAheadOut::from).collect(),
            planned_sets: movement.planned_sets().map(|count| count as u32),
            is_done: movement.is_done(),
            next: NextSetOut::from(&movement.next_set()),
            rest_seconds: movement.rest().map(RestSeconds::count),
            may_change: movement.may_change(),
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
}

impl From<&NotedSet> for LoggedSetOut {
    fn from(noted: &NotedSet) -> Self {
        LoggedSetOut {
            id: noted.set().id().as_str().to_owned(),
            load_kg: noted.set().load().kg(),
            reps: noted.set().reps().count(),
            note: noted.note().to_owned(),
        }
    }
}

// A set still to lift, by its number counted from one.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "SetAhead")]
pub struct SetAheadOut {
    pub number: u32,
    // None where the plan asks for no such set.
    pub aim: Option<AimOut>,
}

impl From<&SetAhead> for SetAheadOut {
    fn from(set: &SetAhead) -> Self {
        SetAheadOut {
            number: set.number() as u32,
            aim: set.aim().map(AimOut::from),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Aim")]
pub struct AimOut {
    // None where nobody planned one and the movement was never lifted before.
    pub load_kg: Option<f64>,
    // None for as many as go.
    pub reps: Option<u32>,
}

impl From<&Aim> for AimOut {
    fn from(aim: &Aim) -> Self {
        AimOut {
            load_kg: aim.load().map(HeldLoad::kg),
            reps: aim.reps().map(TargetReps::count),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NextSet")]
pub struct NextSetOut {
    pub load_kg: f64,
    pub reps: u32,
}

impl From<&RackSet> for NextSetOut {
    fn from(set: &RackSet) -> Self {
        NextSetOut {
            load_kg: set.load().kg(),
            reps: set.reps().count(),
        }
    }
}

// What a person changes of the workout they are in. What they change of a line is over that line as they saw it.
#[derive(uniffi::Enum)]
#[uniffi(name = "WorkoutEdit")]
pub enum WorkoutEditIn {
    // The sets and the rest the line asks from now on.
    Retarget {
        seen: PlanLine,
        line: PlanLine,
    },
    // Another movement in its place, asked what the line was left asking.
    Swap {
        seen: PlanLine,
        line: PlanLine,
        with: String,
    },
    Add {
        movement: String,
    },
    Remove {
        movement: String,
    },
    // To a place in the walk counted from none.
    Move {
        movement: String,
        to: u32,
    },
    // Where the person is, none for where they were, whether they have hidden the workout, and the set that waits there as they have changed it. Numbers that could not be logged are not kept.
    StandAt {
        movement: Option<String>,
        is_hidden: bool,
        dialled: Option<RackSetIn>,
    },
}

impl WorkoutEditIn {
    fn edit(self) -> Option<WorkoutEdit> {
        let id = |id: &String| MovementId::new(id).ok();

        Some(match self {
            WorkoutEditIn::Retarget { seen, line } => WorkoutEdit::Retarget {
                seen: seen.entry()?,
                targets: line.entry()?.targets().clone(),
            },
            WorkoutEditIn::Swap { seen, line, with } => WorkoutEdit::Swap {
                seen: seen.entry()?,
                targets: line.entry()?.targets().clone(),
                with: id(&with)?,
            },
            WorkoutEditIn::Add { movement } => WorkoutEdit::Add(id(&movement)?),
            WorkoutEditIn::Remove { movement } => WorkoutEdit::Remove(id(&movement)?),
            WorkoutEditIn::Move { movement, to } => WorkoutEdit::Move {
                movement: id(&movement)?,
                to: to as usize,
            },
            WorkoutEditIn::StandAt {
                movement,
                is_hidden,
                dialled,
            } => WorkoutEdit::StandAt {
                movement: match movement {
                    Some(movement) => Some(id(&movement)?),
                    None => None,
                },
                is_hidden,
                dialled: match dialled {
                    Some(dialled) => dialled.set()?.ok(),
                    None => None,
                },
            },
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Receipt")]
pub struct ReceiptOut {
    pub workout: String,
    // Its routine's name as it stands, or as it stood where the routine is gone. None where it followed none.
    pub routine_name: Option<String>,
    // Too short to say a record or a comparison of.
    pub is_slight: bool,
    pub minutes: u32,
    pub set_count: u32,
    // None where a set of it cannot be weighed.
    pub volume_kg: Option<f64>,
    pub record: Option<PersonalRecordOut>,
    // The lifted ones in the order they were begun, then the planned ones never begun, then the ones taken out.
    pub movements: Vec<ReceiptMovementOut>,
    pub offer: PlanOfferOut,
    // Whether there is no other workout in the log.
    pub is_first: bool,
}

impl From<&WorkoutReceipt> for ReceiptOut {
    fn from(receipt: &WorkoutReceipt) -> Self {
        let review = receipt.review();

        ReceiptOut {
            workout: receipt.workout().id().as_str().to_owned(),
            routine_name: receipt.routine_name().map(str::to_owned),
            is_slight: review.is_slight(),
            minutes: receipt.minutes(),
            set_count: review.set_count() as u32,
            volume_kg: receipt.volume_kg(),
            record: review.record().map(PersonalRecordOut::from),
            movements: receipt.movements().iter().map(ReceiptMovementOut::from).collect(),
            offer: receipt.changes().map_or(PlanOfferOut::Nothing, |changes| {
                PlanOfferOut::from(changes.offer())
            }),
            is_first: receipt.is_first(),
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

// The best a workout did past what stood before it, by the kind of the record: a load, or reps.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "PersonalRecord")]
pub struct PersonalRecordOut {
    pub kind: RecordKindOut,
    pub movement: String,
    // The set that made it.
    pub load_kg: f64,
    pub reps: u32,
    pub value: f64,
    pub before: f64,
    pub before_ms: i64,
}

impl From<&PersonalRecord> for PersonalRecordOut {
    fn from(record: &PersonalRecord) -> Self {
        let mark = record.mark();
        let previous = record.previous();
        let value = |mark: &Mark| match record.kind() {
            RecordKind::Estimate => mark.stated_kg().unwrap_or(mark.load().kg()),
            RecordKind::Heaviest => mark.load().kg(),
            RecordKind::RepsAtLoad => f64::from(mark.reps().count()),
        };

        PersonalRecordOut {
            kind: RecordKindOut::from(record.kind()),
            movement: record.movement().as_str().to_owned(),
            load_kg: mark.load().kg(),
            reps: mark.reps().count(),
            value: value(&mark),
            before: value(&previous),
            before_ms: EpochOut::millis(previous.at()),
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

// One thing that became of the movement's line in the plan.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LineRevision")]
pub enum LineRevisionOut {
    Added,
    Removed,
    Moved,
    // By its number, counted from one.
    OneSet {
        number: u32,
        before: PlanSet,
        after: PlanSet,
    },
    AllSets {
        before: Vec<PlanSet>,
        after: Vec<PlanSet>,
    },
    Rest {
        before_seconds: Option<u32>,
        after_seconds: Option<u32>,
    },
}

impl From<&LineRevision> for LineRevisionOut {
    fn from(revision: &LineRevision) -> Self {
        let sets = |sets: &[SetTarget]| sets.iter().map(PlanSet::from).collect();

        match revision {
            LineRevision::Added => LineRevisionOut::Added,
            LineRevision::Removed => LineRevisionOut::Removed,
            LineRevision::Moved => LineRevisionOut::Moved,
            LineRevision::OneSet { set, before, after } => LineRevisionOut::OneSet {
                number: *set as u32 + 1,
                before: PlanSet::from(before),
                after: PlanSet::from(after),
            },
            LineRevision::AllSets { before, after } => LineRevisionOut::AllSets {
                before: sets(before),
                after: sets(after),
            },
            LineRevision::Rest { before, after } => LineRevisionOut::Rest {
                before_seconds: before.map(RestSeconds::count),
                after_seconds: after.map(RestSeconds::count),
            },
        }
    }
}

// What a movement is told beside: the plan it fell short of, or the last time where no plan asked for sets.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Beside")]
pub enum BesideOut {
    Planned { sets: Vec<PlanSet> },
    LastTime { sets: u32, reps: u32, load_kg: f64 },
}

impl From<Beside<'_>> for BesideOut {
    fn from(beside: Beside<'_>) -> Self {
        match beside {
            Beside::Planned(line) => {
                let sets = line.targets().sets().unwrap_or_default();
                BesideOut::Planned {
                    sets: sets.iter().map(PlanSet::from).collect(),
                }
            }
            Beside::LastTime(top) => BesideOut::LastTime {
                sets: top.count() as u32,
                reps: top.reps().count(),
                load_kg: top.load().kg(),
            },
        }
    }
}
