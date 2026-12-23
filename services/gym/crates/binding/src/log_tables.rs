use std::collections::BTreeMap;
use std::future::Future;

use domain::ids::{MovementId, RoutineId, SetId, WorkoutId};
use domain::reads::history::PageCursor;
use domain::time::EpochMillis;
use domain::values::{HeldLoad, Reps, SetNumber};
use domain::workout::{LoggedSet, Span, Workout};
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;

use crate::declarations::GymType;
use crate::errors::CodecError;
use crate::records::{GymRecord, StoredRecord};

// An alive workout as `gym.sessions` holds it: when it was, and the routine it was started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkoutRow {
    id: WorkoutId,
    started_at: EpochMillis,
    finished_at: Option<EpochMillis>,
    routine: Option<RoutineId>,
}

impl WorkoutRow {
    pub fn new(
        id: WorkoutId,
        started_at: EpochMillis,
        finished_at: Option<EpochMillis>,
        routine: Option<RoutineId>,
    ) -> Self {
        Self {
            id,
            started_at,
            finished_at,
            routine,
        }
    }

    pub fn id(&self) -> &WorkoutId {
        &self.id
    }

    pub fn started_at(&self) -> EpochMillis {
        self.started_at
    }

    pub fn finished_at(&self) -> Option<EpochMillis> {
        self.finished_at
    }

    pub fn routine(&self) -> Option<&RoutineId> {
        self.routine.as_ref()
    }
}

// The routine's id outlives the routine, so the log still filters by it.
impl GymRecord for WorkoutRow {
    const TYPE: GymType = GymType::Workout;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let workout = Workout::decode(record)?;
        Ok(Self::new(
            workout.id().clone(),
            workout.started_at(),
            workout.finish().map(|finish| finish.at()),
            workout.history_routine().cloned(),
        ))
    }
}

// An alive set as `gym.sets` holds it: everything the log's reads count, and no note.
#[derive(Clone, Debug, PartialEq)]
pub struct SetRow {
    id: SetId,
    workout: WorkoutId,
    movement: MovementId,
    number: SetNumber,
    load: HeldLoad,
    reps: Reps,
    completed_at: EpochMillis,
}

impl SetRow {
    pub fn new(
        id: SetId,
        workout: WorkoutId,
        movement: MovementId,
        number: SetNumber,
        load: HeldLoad,
        reps: Reps,
        completed_at: EpochMillis,
    ) -> Self {
        Self {
            id,
            workout,
            movement,
            number,
            load,
            reps,
            completed_at,
        }
    }

    pub fn id(&self) -> &SetId {
        &self.id
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn number(&self) -> SetNumber {
        self.number
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn completed_at(&self) -> EpochMillis {
        self.completed_at
    }
}

// A set is numbered as it is admitted, so one without a number is no set the engine kept.
impl GymRecord for SetRow {
    const TYPE: GymType = GymType::Set;

    fn decode(record: &StoredRecord<'_>) -> Result<Self, CodecError> {
        let set = LoggedSet::decode(record)?;
        let number = set.number().ok_or_else(|| record.unset("setNumber"))?;
        Ok(Self::new(
            set.id().clone(),
            set.workout().clone(),
            set.movement().clone(),
            number,
            set.load(),
            set.reps(),
            set.completed_at(),
        ))
    }
}

// `gym.sessions`, one row an alive workout. A row found here is read again as the engine holds it before it decides.
pub trait WorkoutTable<H>: Send + Sync {
    // Every open workout; data from before the rule may hold more than one.
    fn find_open(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<WorkoutId>, StoreFault>> + Send;

    // Of the finished workouts but `own` whose time crosses the span, the one that started first, then by id.
    fn find_first_crossed(
        &self,
        handle: &mut H,
        account: &AccountId,
        span: Span,
        own: &WorkoutId,
    ) -> impl Future<Output = Result<Option<WorkoutId>, StoreFault>> + Send;

    // The newest workouts the cursor is after, open ones among them, newest first.
    fn find_page(
        &self,
        handle: &mut H,
        account: &AccountId,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> impl Future<Output = Result<Vec<WorkoutId>, StoreFault>> + Send;

    fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<WorkoutRow>, StoreFault>> + Send;

    fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        rows: &[WorkoutRow],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        ids: &[WorkoutId],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn erase(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

// `gym.sets`, one row an alive set.
pub trait SetTable<H>: Send + Sync {
    fn find_by_workouts(
        &self,
        handle: &mut H,
        account: &AccountId,
        workouts: &[WorkoutId],
    ) -> impl Future<Output = Result<Vec<SetRow>, StoreFault>> + Send;

    fn find_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> impl Future<Output = Result<Vec<SetRow>, StoreFault>> + Send;

    fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<SetRow>, StoreFault>> + Send;

    // How many sets of each of these movements the log holds. One that was never logged is left out.
    fn count_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> impl Future<Output = Result<BTreeMap<MovementId, usize>, StoreFault>> + Send;

    fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        rows: &[SetRow],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        ids: &[SetId],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn erase(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}
