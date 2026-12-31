use std::convert::Infallible;
use std::sync::Arc;

use device_app::entry::Entry;
use device_app::gym::{MadeMovement, TypedMovement, TypedRoutine};
use device_app::report::CallName;
use device_app::turn::{Answer, End, Turn};
use device_gym::errors::Refused;
use device_gym::history::logbook::LogReach;
use device_gym::picture::GymPicture;
use device_gym::refused_change::{RefusedChange, RefusedSet, WhyRefused};
use device_gym::routine_save::RoutineSave;
use device_gym::routines::{LastTrained, ListedRoutine};
use device_kit::acts::Held;
use product_gym::errors::{RecordRef, ValueError};
use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::{Equipment, LoadCount, Loading, Movement, Pattern};
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::plan_edit::PlanEditRefusal;
use product_gym::routine::Routine;
use product_gym::values::{HeldLoad, Load, Name, RestSeconds, TargetReps};

use crate::device::Device;
use crate::gym_proposals::{OutdatedBy, ProposalVerdict};
use crate::turn::{FailureOut, TurnOut};
use crate::workout::{EpochOut, WorkoutStateOut};

// What a routine may hold, for a form to say before it is handed back.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct GymLimits {
    pub name_length: u32,
    pub lines: u32,
    pub sets: u32,
    pub reps: u32,
    pub load_kg: u32,
    pub load_decimals: u32,
}

#[uniffi::export]
pub fn gym_limits() -> GymLimits {
    GymLimits {
        name_length: *Name::CHARS.end() as u32,
        lines: *RoutineSave::LINES.end() as u32,
        sets: *Targets::SCHEME.end() as u32,
        reps: *TargetReps::RANGE.end(),
        load_kg: Load::MAX_KG as u32,
        load_decimals: 2,
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RefusedChange")]
pub struct RefusedChangeOut {
    pub id: String,
    pub why: RefusedWhy,
    // The set that no workout has, where it was one.
    pub set: Option<RefusedSetOut>,
}

impl From<&RefusedChange> for RefusedChangeOut {
    fn from(refused: &RefusedChange) -> Self {
        RefusedChangeOut {
            id: refused.as_read().id().to_owned(),
            why: refused.why().into(),
            set: refused.set().map(RefusedSetOut::from),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RefusedSet")]
pub struct RefusedSetOut {
    // None of a movement that is no longer known.
    pub movement: Option<String>,
    pub load_kg: f64,
    pub reps: u32,
}

impl From<&RefusedSet> for RefusedSetOut {
    fn from(set: &RefusedSet) -> Self {
        RefusedSetOut {
            movement: set.movement().map(|name| name.as_str().to_owned()),
            load_kg: set.load().kg(),
            reps: set.reps().count(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RefusedWhy {
    ChangedElsewhere,
    Gone,
    ThereAlready,
    // As many of them as there may be are there.
    Full { cap: u64 },
    WeighInAhead,
    WorkoutFinished,
    WorkoutOpen,
    // It crosses another workout.
    WorkoutOverlap,
    WorkoutChanged,
    WorkoutUndated,
    MovementGone,
    MovementLogged,
    ProposalSettled,
    ProposalOutdated,
    Other,
}

impl From<WhyRefused> for RefusedWhy {
    fn from(why: WhyRefused) -> Self {
        match why {
            WhyRefused::ChangedElsewhere => RefusedWhy::ChangedElsewhere,
            WhyRefused::Gone => RefusedWhy::Gone,
            WhyRefused::ThereAlready => RefusedWhy::ThereAlready,
            WhyRefused::Full { cap } => RefusedWhy::Full { cap },
            WhyRefused::WeighInAhead => RefusedWhy::WeighInAhead,
            WhyRefused::WorkoutFinished => RefusedWhy::WorkoutFinished,
            WhyRefused::WorkoutOpen => RefusedWhy::WorkoutOpen,
            WhyRefused::WorkoutOverlap => RefusedWhy::WorkoutOverlap,
            WhyRefused::WorkoutChanged => RefusedWhy::WorkoutChanged,
            WhyRefused::WorkoutUndated => RefusedWhy::WorkoutUndated,
            WhyRefused::MovementGone => RefusedWhy::MovementGone,
            WhyRefused::MovementLogged => RefusedWhy::MovementLogged,
            WhyRefused::ProposalSettled => RefusedWhy::ProposalSettled,
            WhyRefused::ProposalOutdated => RefusedWhy::ProposalOutdated,
            WhyRefused::Other => RefusedWhy::Other,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum NameFault {
    Blank,
    TooLong,
}

impl NameFault {
    fn new(refused: &ValueError) -> Option<NameFault> {
        match refused {
            ValueError::TextLength { length, range, .. } if length < range.start() => {
                Some(NameFault::Blank)
            }
            ValueError::TextLength { .. } => Some(NameFault::TooLong),
            ValueError::NotFinite(_)
            | ValueError::LoadBound
            | ValueError::LoadCents
            | ValueError::Range { .. }
            | ValueError::Step
            | ValueError::BodyWeight
            | ValueError::Day
            | ValueError::Instant
            | ValueError::EditEmpty
            | ValueError::Nul(_) => None,
        }
    }
}

// What is wrong with a routine's or a movement's name as it is typed.
#[uniffi::export]
pub fn name_fault(typed: String) -> Result<Option<NameFault>, FailureOut> {
    FailureOut::or_read("gym.name_fault", || {
        let refused = Name::typed(&typed).err()?;

        NameFault::new(&refused)
    })
}

// Whether a movement loaded like this may carry less than nothing.
#[uniffi::export]
pub fn takes_assistance(loading: MovementLoading) -> Result<bool, FailureOut> {
    FailureOut::or_read("gym.takes_assistance", || {
        loading.loading().is_some_and(Loading::takes_assistance)
    })
}

// An act is asked with the gym its screen shows.
#[uniffi::export]
impl Device {
    pub fn gym(&self) -> GymReadOut {
        GymReadOut::from(self.0.gym_picture())
    }

    // What a person sees of it first, in a fraction of the time. Where its log is not read yet, the whole is asked for next.
    pub fn first_gym(&self) -> GymReadOut {
        GymReadOut::from(self.0.first_gym_picture())
    }

    pub fn save_routine(&self, gym: Arc<HeldGym>, routine: TypedRoutineIn) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.save_routine", || {
            Some(self.0.save_routine(&gym.0, routine.typed()?))
        })
    }

    pub fn delete_routine(&self, gym: Arc<HeldGym>, id: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.delete_routine", || {
            let id = RoutineId::new(&id).ok()?;

            Some(self.0.delete_routine(&gym.0, id))
        })
    }

    pub fn close_refused_change(&self, gym: Arc<HeldGym>) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.close_refused_change", || {
            Some(self.0.close_refused_change(&gym.0))
        })
    }

    pub fn save_movement(&self, gym: Arc<HeldGym>, movement: TypedMovementIn) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.save_movement", || {
            Some(self.0.save_movement(&gym.0, movement.typed()?))
        })
    }

    pub fn mint_routine_id(&self, gym: Arc<HeldGym>) -> MintedIdOut {
        let (id, turn) = self.0.mint_routine_id(&gym.0);

        MintedIdOut {
            id: id.map(|id| id.as_str().to_owned()),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn mint_movement_id(&self, gym: Arc<HeldGym>) -> MintedIdOut {
        let (id, turn) = self.0.mint_movement_id(&gym.0);

        MintedIdOut {
            id: id.map(|id| id.as_str().to_owned()),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymRead")]
pub struct GymReadOut {
    // None where the gym could not be read.
    pub gym: Option<Arc<HeldGym>>,
    pub turn: TurnOut,
}

impl From<(Option<Held<GymPicture>>, Turn)> for GymReadOut {
    fn from((gym, turn): (Option<Held<GymPicture>>, Turn)) -> Self {
        GymReadOut {
            gym: gym.map(|gym| Arc::new(HeldGym(gym))),
            turn: TurnOut::from(&turn),
        }
    }
}

// How much of its log a gym can tell. Until that is all of it, nobody may say that there is none.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LogReach")]
pub enum LogReachOut {
    // It is read next.
    NotReadYet,
    // More is still to come from the account, or a record of it is one that this build cannot read.
    NotWhole,
    Whole,
}

impl From<LogReach> for LogReachOut {
    fn from(reach: LogReach) -> Self {
        match reach {
            LogReach::NotReadYet => LogReachOut::NotReadYet,
            LogReach::NotWhole => LogReachOut::NotWhole,
            LogReach::Whole => LogReachOut::Whole,
        }
    }
}

// An id for what an editor makes before it is saved, or none where the gym gave none.
#[derive(uniffi::Record)]
#[uniffi(name = "MintedId")]
pub struct MintedIdOut {
    pub id: Option<String>,
    pub turn: TurnOut,
}

// The routines, the movements and the open workout as they stood at one moment. It never changes: after a change another one is read.
#[derive(uniffi::Object)]
pub struct HeldGym(pub(crate) Held<GymPicture>);

#[uniffi::export]
impl HeldGym {
    // The workout a person is in.
    pub fn workout(&self) -> Result<WorkoutStateOut, FailureOut> {
        FailureOut::or_read("gym.workout", || {
            WorkoutStateOut::from(self.0.shown().workout())
        })
    }

    // A change that the account did not take, and nobody has closed.
    pub fn refused_change(&self) -> Result<Option<RefusedChangeOut>, FailureOut> {
        FailureOut::or_read("gym.refused_change", || {
            self.0.shown().refused().map(RefusedChangeOut::from)
        })
    }

    // Whether all the person keeps in the gym is here. Until it is, nobody can say that they have no routine.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.is_whole", || self.0.shown().is_whole())
    }

    // How much its log can tell: the last sets, the trainings of a routine and the foremost movements.
    pub fn log_reach(&self) -> Result<LogReachOut, FailureOut> {
        FailureOut::or_read("gym.log_reach", || {
            LogReachOut::from(self.0.shown().log_reach())
        })
    }

    // The one trained last first, once the whole log is here.
    pub fn routines(&self) -> Result<Vec<ListedRoutineOut>, FailureOut> {
        FailureOut::or_read("gym.routines", || {
            self.0.shown().listed_routines().iter().map(ListedRoutineOut::from).collect()
        })
    }

    // The routine to begin with one tap, by its id: the one trained last, or the first of them. None where there is none.
    pub fn routine_at_hand(&self) -> Result<Option<String>, FailureOut> {
        FailureOut::or_read("gym.routine_at_hand", || {
            self.0.shown().routine_at_hand().map(|routine| routine.id().as_str().to_owned())
        })
    }

    // Those whose name, or a name they went by, holds the words: all of them where there are none.
    pub fn movements(&self, words: String) -> Result<Vec<MovementOut>, FailureOut> {
        FailureOut::or_read("gym.movements", || {
            let found = self.0.shown().program().catalogue().search(&words).into_iter();

            found.map(MovementOut::from).collect()
        })
    }

    // The few that a person most likely looks for, by their latest workouts. None where the log cannot be read.
    pub fn foremost(&self) -> Result<Vec<MovementOut>, FailureOut> {
        FailureOut::or_read("gym.foremost", || {
            let Some(logbook) = self.0.shown().logbook() else {
                return Vec::new();
            };
            let foremost = logbook.foremost(self.0.shown().program().catalogue()).into_iter();

            foremost.map(MovementOut::from).collect()
        })
    }

    // None where the gym has no such movement, or no longer has it.
    pub fn movement(&self, id: String) -> Result<Option<MovementOut>, FailureOut> {
        FailureOut::or_read("gym.movement", || {
            let id = MovementId::new(&id).ok()?;

            self.0.shown().program().catalogue().find(&id).map(MovementOut::from)
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "HeldRoutine")]
pub struct RoutineOut {
    pub id: String,
    pub name: String,
    pub lines: Vec<PlanLine>,
}

impl From<&Routine> for RoutineOut {
    fn from(routine: &Routine) -> Self {
        RoutineOut {
            id: routine.id().as_str().to_owned(),
            name: routine.name().as_str().to_owned(),
            lines: routine.entries().iter().map(PlanLine::from).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LastTrained")]
pub enum LastTrainedOut {
    // Until the whole log is here.
    NotKnown,
    Never,
    At { started_at_ms: i64 },
}

impl From<LastTrained> for LastTrainedOut {
    fn from(last_trained: LastTrained) -> Self {
        match last_trained {
            LastTrained::NotKnown => LastTrainedOut::NotKnown,
            LastTrained::Never => LastTrainedOut::Never,
            LastTrained::At(at) => LastTrainedOut::At {
                started_at_ms: EpochOut::millis(at),
            },
        }
    }
}

// A routine as the list of them shows it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ListedRoutine")]
pub struct ListedRoutineOut {
    pub routine: RoutineOut,
    pub last_trained: LastTrainedOut,
}

impl From<&ListedRoutine<'_>> for ListedRoutineOut {
    fn from(listed: &ListedRoutine<'_>) -> Self {
        ListedRoutineOut {
            routine: RoutineOut::from(listed.routine()),
            last_trained: LastTrainedOut::from(listed.last_trained()),
        }
    }
}

// A line of a routine, as it is shown and as an editor hands it back.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct PlanLine {
    pub movement: String,
    // None where the line leaves its sets to the lifter.
    pub sets: Option<Vec<PlanSet>>,
    pub rest_seconds: Option<u32>,
}

impl From<&PlanEntry> for PlanLine {
    fn from(entry: &PlanEntry) -> Self {
        let sets = entry.targets().sets();

        PlanLine {
            movement: entry.movement().as_str().to_owned(),
            sets: sets.map(|sets| sets.iter().map(PlanSet::from).collect()),
            rest_seconds: entry.targets().rest().map(RestSeconds::count),
        }
    }
}

impl PlanLine {
    pub(crate) fn entry(&self) -> Option<PlanEntry> {
        let movement = MovementId::new(&self.movement).ok()?;
        let sets = match &self.sets {
            Some(sets) => Some(sets.iter().map(PlanSet::target).collect::<Option<_>>()?),
            None => None,
        };
        let rest = match self.rest_seconds {
            Some(seconds) => Some(RestSeconds::new(i64::from(seconds)).ok()?),
            None => None,
        };

        Some(PlanEntry::new(movement, Targets::new(sets, rest)))
    }
}

// What a line asks of one set; either half may be left to the lifter.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct PlanSet {
    pub reps: Option<u32>,
    pub load_kg: Option<f64>,
}

impl From<&SetTarget> for PlanSet {
    fn from(target: &SetTarget) -> Self {
        PlanSet {
            reps: target.reps().map(TargetReps::count),
            load_kg: target.load().map(HeldLoad::kg),
        }
    }
}

impl PlanSet {
    fn target(&self) -> Option<SetTarget> {
        let reps = match self.reps {
            Some(reps) => Some(TargetReps::new(i64::from(reps)).ok()?),
            None => None,
        };
        let load = match self.load_kg {
            Some(kg) => Some(HeldLoad::new(kg).ok()?),
            None => None,
        };

        Some(SetTarget::new(reps, load))
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "HeldMovement")]
pub struct MovementOut {
    pub id: String,
    pub name: String,
    pub pattern: MovementPattern,
    pub loading: MovementLoading,
    // The names it went by, which the search finds it under too.
    pub former_names: Vec<String>,
}

impl From<&Movement> for MovementOut {
    fn from(movement: &Movement) -> Self {
        MovementOut {
            id: movement.id().as_str().to_owned(),
            name: movement.name().as_str().to_owned(),
            pattern: MovementPattern::from(movement.pattern()),
            loading: MovementLoading::from(movement.loading()),
            former_names: movement
                .aliases()
                .names()
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum MovementPattern {
    Squat,
    Hinge,
    Press,
    Pull,
    Carry,
    Core,
    Isolation,
}

impl From<Pattern> for MovementPattern {
    fn from(pattern: Pattern) -> Self {
        match pattern {
            Pattern::Squat => MovementPattern::Squat,
            Pattern::Hinge => MovementPattern::Hinge,
            Pattern::Press => MovementPattern::Press,
            Pattern::Pull => MovementPattern::Pull,
            Pattern::Carry => MovementPattern::Carry,
            Pattern::Core => MovementPattern::Core,
            Pattern::Isolation => MovementPattern::Isolation,
        }
    }
}

impl From<MovementPattern> for Pattern {
    fn from(pattern: MovementPattern) -> Self {
        match pattern {
            MovementPattern::Squat => Pattern::Squat,
            MovementPattern::Hinge => Pattern::Hinge,
            MovementPattern::Press => Pattern::Press,
            MovementPattern::Pull => Pattern::Pull,
            MovementPattern::Carry => Pattern::Carry,
            MovementPattern::Core => Pattern::Core,
            MovementPattern::Isolation => Pattern::Isolation,
        }
    }
}

// What a movement is loaded with. Dumbbells alone are counted.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum MovementLoading {
    Barbell,
    OneDumbbell,
    PairOfDumbbells,
    Machine,
    Cable,
    Bodyweight,
    Kettlebell,
    Other,
}

impl From<Loading> for MovementLoading {
    fn from(loading: Loading) -> Self {
        match loading.equipment() {
            Equipment::Barbell => MovementLoading::Barbell,
            Equipment::Dumbbell => match loading.dumbbells() {
                Some(LoadCount::One) => MovementLoading::OneDumbbell,
                Some(LoadCount::Pair) | None => MovementLoading::PairOfDumbbells,
            },
            Equipment::Machine => MovementLoading::Machine,
            Equipment::Cable => MovementLoading::Cable,
            Equipment::Bodyweight => MovementLoading::Bodyweight,
            Equipment::Kettlebell => MovementLoading::Kettlebell,
            Equipment::Other => MovementLoading::Other,
        }
    }
}

impl MovementLoading {
    fn loading(&self) -> Option<Loading> {
        let (equipment, load_count) = match self {
            MovementLoading::Barbell => (Equipment::Barbell, LoadCount::Pair),
            MovementLoading::OneDumbbell => (Equipment::Dumbbell, LoadCount::One),
            MovementLoading::PairOfDumbbells => (Equipment::Dumbbell, LoadCount::Pair),
            MovementLoading::Machine => (Equipment::Machine, LoadCount::Pair),
            MovementLoading::Cable => (Equipment::Cable, LoadCount::Pair),
            MovementLoading::Bodyweight => (Equipment::Bodyweight, LoadCount::Pair),
            MovementLoading::Kettlebell => (Equipment::Kettlebell, LoadCount::Pair),
            MovementLoading::Other => (Equipment::Other, LoadCount::Pair),
        };

        Loading::new(equipment, i64::from(load_count.count())).ok()
    }
}

// A movement as a person made it in its form.
#[derive(uniffi::Record)]
#[uniffi(name = "MadeMovement")]
pub struct MadeMovementIn {
    pub id: String,
    pub name: String,
    pub pattern: MovementPattern,
    pub loading: MovementLoading,
}

impl MadeMovementIn {
    pub(crate) fn made(self) -> Option<MadeMovement> {
        let id = MovementId::new(&self.id).ok()?;
        let pattern = Pattern::from(self.pattern);

        Some(MadeMovement::new(
            id,
            self.name,
            pattern,
            self.loading.loading()?,
        ))
    }
}

// A movement as a person left its form.
#[derive(uniffi::Enum)]
#[uniffi(name = "TypedMovement")]
pub enum TypedMovementIn {
    New {
        movement: MadeMovementIn,
    },
    Edited {
        id: String,
        name: String,
        loading: MovementLoading,
    },
}

impl TypedMovementIn {
    fn typed(self) -> Option<TypedMovement> {
        Some(match self {
            TypedMovementIn::New { movement } => TypedMovement::New(movement.made()?),
            TypedMovementIn::Edited { id, name, loading } => TypedMovement::Edited {
                id: MovementId::new(&id).ok()?,
                name,
                loading: loading.loading()?,
            },
        })
    }
}

// A routine as a person left its editor, with the movements that wait for it.
#[derive(uniffi::Record)]
#[uniffi(name = "TypedRoutine")]
pub struct TypedRoutineIn {
    pub id: String,
    pub is_new: bool,
    pub name: String,
    pub lines: Vec<PlanLine>,
    pub movements: Vec<TypedMovementIn>,
}

impl TypedRoutineIn {
    fn typed(self) -> Option<TypedRoutine> {
        let id = RoutineId::new(&self.id).ok()?;
        let lines = self.lines.iter().map(PlanLine::entry).collect::<Option<_>>()?;
        let movements = self.movements.into_iter();
        let movements = movements.map(TypedMovementIn::typed).collect::<Option<_>>()?;

        let routine = TypedRoutine::new(id, self.name, lines).with_movements(movements);
        match self.is_new {
            true => Some(routine),
            false => Some(routine.edited()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymRecord")]
pub enum RecordOut {
    Routine { id: String },
    Movement { id: String },
    Workout { id: String },
    Set { id: String },
    Note { id: String },
    Proposal { id: String },
}

impl From<&RecordRef> for RecordOut {
    fn from(record: &RecordRef) -> Self {
        match record {
            RecordRef::Routine(id) => RecordOut::Routine {
                id: id.as_str().to_owned(),
            },
            RecordRef::Movement(id) => RecordOut::Movement {
                id: id.as_str().to_owned(),
            },
            RecordRef::Workout(id) => RecordOut::Workout {
                id: id.as_str().to_owned(),
            },
            RecordRef::Set(id) => RecordOut::Set {
                id: id.as_str().to_owned(),
            },
            RecordRef::Note(id) => RecordOut::Note {
                id: id.as_str().to_owned(),
            },
            RecordRef::RoutineProposal(id) => RecordOut::Proposal {
                id: id.as_str().to_owned(),
            },
            RecordRef::WorkoutProposal(id) => RecordOut::Proposal {
                id: id.as_str().to_owned(),
            },
            RecordRef::LogShare(_) => unreachable!("no act here is over a shared log"),
        }
    }
}

// Why an act was not done, for the form to say. A line and a set are counted from none.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymRefusal")]
pub enum GymRefusalOut {
    NameBlank,
    NameTooLong,
    LineCount,
    SetCount { line: u32 },
    LoadBound { line: u32, set: u32 },
    // Below zero on a movement that nothing assists.
    LoadFloor { line: u32, set: u32 },
    // The routines are not the ones that were put in order.
    OtherRoutines,
    Gone { record: RecordOut },
    Taken { record: RecordOut },
    // What the act changes was changed since by another.
    Stale { record: RecordOut },
    // One workout is open at a time, and this one is.
    WorkoutOpen { id: String },
    WorkoutFinished { id: String },
    // The phone's clock says no time a workout can begin or end at.
    WorkoutUndated,
    MovementUnknown { id: String },
    // Past the least or the most reps a set can have.
    Reps,
    NoteTooLong,
    SetLoadBound,
    // Below zero on a movement that nothing assists.
    SetLoadFloor,
    SetsSpent,
    // Lighter or heavier than a person can be.
    BodyWeight,
    // Of a day that has not come yet.
    WeighInAhead,
    // Another set of the movement waits by now than the one that was logged.
    OtherSet { id: String },
    // The workout follows no plan, so there is none to change.
    PlanAbsent,
    // The movement is not in the workout.
    MovementAbsent { id: String },
    // It has sets logged, so its line stands as it was lifted.
    MovementLogged { id: String },
    // The workout has the movement already.
    MovementRepeated,
    // Nothing is written on a note's first line, which names it.
    NoteBlank,
    CoachNoteTooLong,
    // As many notes as Coach reads are there already.
    NotesFull,
    // The person said the other thing to it before.
    ProposalSettled { verdict: ProposalVerdict },
    // What it would change was changed since, and nothing of it is applied.
    ProposalOutdated { why: OutdatedBy },
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymEnd")]
pub enum GymEndOut {
    Done,
    Refused { refusal: GymRefusalOut },
    NotWritten,
    // Whether it was written shows once the gym is read again.
    NotKnown,
}

impl From<&PlanEditRefusal> for GymRefusalOut {
    fn from(refusal: &PlanEditRefusal) -> Self {
        match refusal {
            PlanEditRefusal::Logged(id) => GymRefusalOut::MovementLogged {
                id: id.as_str().to_owned(),
            },
            PlanEditRefusal::UnknownMovement(id) => GymRefusalOut::MovementUnknown {
                id: id.as_str().to_owned(),
            },
            PlanEditRefusal::Repeated { .. } => GymRefusalOut::MovementRepeated,
            PlanEditRefusal::SetCount { line } => GymRefusalOut::SetCount { line: *line as u32 },
            PlanEditRefusal::LoadBound { line, set } => GymRefusalOut::LoadBound {
                line: *line as u32,
                set: *set as u32,
            },
            PlanEditRefusal::LineCount => GymRefusalOut::LineCount,
            PlanEditRefusal::OutOfPlan { .. } => {
                unreachable!(
                    "an edit is made over the lines and the sets of the plan it is held to"
                )
            }
        }
    }
}

impl From<&Refused> for GymEndOut {
    fn from(refused: &Refused) -> Self {
        let refusal = match refused {
            Refused::Name(error) => match NameFault::new(error) {
                Some(NameFault::Blank) => GymRefusalOut::NameBlank,
                Some(NameFault::TooLong) => GymRefusalOut::NameTooLong,
                None => return GymEndOut::NotWritten,
            },
            Refused::LineCount => GymRefusalOut::LineCount,
            Refused::SetCount { line } => GymRefusalOut::SetCount { line: *line as u32 },
            Refused::LoadBound(place) => GymRefusalOut::LoadBound {
                line: place.line as u32,
                set: place.set as u32,
            },
            Refused::LoadFloor(place) => GymRefusalOut::LoadFloor {
                line: place.line as u32,
                set: place.set as u32,
            },
            Refused::OtherRoutines => GymRefusalOut::OtherRoutines,
            Refused::Gone(record) => GymRefusalOut::Gone {
                record: RecordOut::from(record),
            },
            Refused::Taken(record) => GymRefusalOut::Taken {
                record: RecordOut::from(record),
            },
            Refused::Stale(record) => GymRefusalOut::Stale {
                record: RecordOut::from(record),
            },
            Refused::WorkoutOpen(id) => GymRefusalOut::WorkoutOpen {
                id: id.as_str().to_owned(),
            },
            Refused::WorkoutFinished(id) => GymRefusalOut::WorkoutFinished {
                id: id.as_str().to_owned(),
            },
            Refused::WorkoutUndated => GymRefusalOut::WorkoutUndated,
            Refused::UnknownMovement(id) => GymRefusalOut::MovementUnknown {
                id: id.as_str().to_owned(),
            },
            Refused::SetReps => GymRefusalOut::Reps,
            Refused::SetNote => GymRefusalOut::NoteTooLong,
            Refused::SetLoadBound => GymRefusalOut::SetLoadBound,
            Refused::SetLoadFloor => GymRefusalOut::SetLoadFloor,
            Refused::SetNumberSpent => GymRefusalOut::SetsSpent,
            Refused::BodyWeight => GymRefusalOut::BodyWeight,
            Refused::WeighInAhead => GymRefusalOut::WeighInAhead,
            Refused::PlanAbsent => GymRefusalOut::PlanAbsent,
            Refused::OtherSet(id) => GymRefusalOut::OtherSet {
                id: id.as_str().to_owned(),
            },
            Refused::NotInWorkout(id) => GymRefusalOut::MovementAbsent {
                id: id.as_str().to_owned(),
            },
            Refused::PlanEdit(refusal) => GymRefusalOut::from(refusal),
            // A title that is cut from the text is never too long.
            Refused::NoteTitle => GymRefusalOut::NoteBlank,
            Refused::NoteBody => GymRefusalOut::CoachNoteTooLong,
            Refused::NotesFull => GymRefusalOut::NotesFull,
            Refused::ProposalSettled(verdict) => GymRefusalOut::ProposalSettled {
                verdict: ProposalVerdict::from(*verdict),
            },
            Refused::ProposalOutdated(outdated) => GymRefusalOut::ProposalOutdated {
                why: OutdatedBy::from(*outdated),
            },
        };

        GymEndOut::Refused { refusal }
    }
}

// Why an act was refused, as Kotlin is told of it.
pub(crate) trait RefusedAct {
    fn told(&self) -> GymEndOut;
}

impl RefusedAct for Refused {
    fn told(&self) -> GymEndOut {
        GymEndOut::from(self)
    }
}

impl RefusedAct for Infallible {
    fn told(&self) -> GymEndOut {
        match *self {}
    }
}

impl<R: RefusedAct> From<&End<R>> for GymEndOut {
    fn from(end: &End<R>) -> Self {
        match end {
            End::Done(()) => GymEndOut::Done,
            End::Refused(refused) => refused.told(),
            End::NotWritten => GymEndOut::NotWritten,
            End::NotKnown => GymEndOut::NotKnown,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymAnswer")]
pub struct GymAnswerOut {
    pub end: GymEndOut,
    pub turn: TurnOut,
}

impl GymAnswerOut {
    // The app hands back ids it was given and numbers its form has judged, so one that cannot be is a mistake of its own.
    pub(crate) fn or_mistaken<R: RefusedAct>(
        call: &'static str,
        act: impl FnOnce() -> Option<Answer<R>>,
    ) -> GymAnswerOut {
        let answered = Entry::new().run(CallName::new(call), || {
            act().map(|answer| GymAnswerOut::from(&answer))
        });
        let turn = match answered {
            Ok(Some(answer)) => return answer,
            Ok(None) => Turn::default(),
            Err(report) => Turn::default().with_report(report),
        };

        GymAnswerOut {
            end: GymEndOut::NotWritten,
            turn: TurnOut::from(&turn),
        }
    }
}

impl<R: RefusedAct> From<&Answer<R>> for GymAnswerOut {
    fn from(answer: &Answer<R>) -> Self {
        GymAnswerOut {
            end: GymEndOut::from(answer.end()),
            turn: TurnOut::from(answer.turn()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_are_the_last_values_that_are_taken() {
        let limits = gym_limits();
        let kg = f64::from(limits.load_kg);
        let finest = 10f64.powi(-(limits.load_decimals as i32));

        assert!(Load::new(kg).is_ok() && Load::new(kg + 1.0).is_err());
        assert!(Load::new(finest).is_ok() && Load::new(finest / 10.0).is_err());

        let name = |length: u32| "a".repeat(length as usize);
        assert_eq!(name_fault(name(limits.name_length)).unwrap(), None);
        let longer = name_fault(name(limits.name_length + 1)).unwrap();
        assert_eq!(longer, Some(NameFault::TooLong));
        assert_eq!(name_fault("  ".to_owned()).unwrap(), Some(NameFault::Blank));
    }

    #[test]
    fn every_pattern_and_every_loading_comes_back_from_kotlin_as_it_went() {
        for pattern in Pattern::all() {
            assert_eq!(Pattern::from(MovementPattern::from(pattern)), pattern);
        }

        for equipment in Equipment::all() {
            for load_count in 1..=2 {
                let loading = Loading::new(equipment, load_count).unwrap();
                let handed_back = MovementLoading::from(loading).loading();
                assert_eq!(handed_back, Some(loading));
            }
        }
    }

    #[test]
    fn a_name_is_refused_as_blank_or_as_too_long() {
        let refusal = |name: &str| {
            let refused = Refused::Name(Name::typed(name).unwrap_err());
            GymEndOut::from(&refused)
        };

        let blank = GymRefusalOut::NameBlank;
        let too_long = GymRefusalOut::NameTooLong;
        assert_eq!(refusal("  "), GymEndOut::Refused { refusal: blank });
        assert_eq!(
            refusal(&"a".repeat(61)),
            GymEndOut::Refused { refusal: too_long }
        );
    }

    #[test]
    fn each_reason_of_a_refusal_keeps_its_name() {
        let whys = [
            WhyRefused::ChangedElsewhere,
            WhyRefused::Gone,
            WhyRefused::ThereAlready,
            WhyRefused::Full { cap: 100 },
            WhyRefused::WeighInAhead,
            WhyRefused::WorkoutFinished,
            WhyRefused::WorkoutOpen,
            WhyRefused::WorkoutOverlap,
            WhyRefused::WorkoutChanged,
            WhyRefused::WorkoutUndated,
            WhyRefused::MovementGone,
            WhyRefused::MovementLogged,
            WhyRefused::ProposalSettled,
            WhyRefused::ProposalOutdated,
            WhyRefused::Other,
        ];

        assert_eq!(
            whys.map(|why| format!("{:?}", RefusedWhy::from(why))),
            whys.map(|why| format!("{why:?}"))
        );
    }
}
