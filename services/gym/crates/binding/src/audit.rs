use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use product_gym::body::{Preferences, WeighIn};
use product_gym::coach::{Message, Thread};
use product_gym::ids::{SetId, WorkoutId};
use product_gym::movement::{MovementOverride, OwnMovement};
use product_gym::note::Note;
use product_gym::proposal::{RoutineProposal, WorkoutProposal};
use product_gym::routine::{Routine, RoutineCreation};
use product_gym::workout::{LoggedSet, NotedSet};
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;
use sync_server::ports::product::ProductType;
use sync_server::ports::store::ReadTransaction;

use crate::declarations::{Declarations, GymType};
use crate::errors::CodecError;
use crate::log_tables::{SetTable, WorkoutRow, WorkoutTable};
use crate::records::{GymRecord, StoredRecord};

// A row the log's tables hold otherwise than the engine's rows make it: either side may have none.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference<R> {
    rebuilt: Option<R>,
    held: Option<R>,
}

impl<R: PartialEq> Difference<R> {
    pub fn new(rebuilt: Option<R>, held: Option<R>) -> Self {
        Self { rebuilt, held }
    }

    pub fn rebuilt(&self) -> Option<&R> {
        self.rebuilt.as_ref()
    }

    pub fn held(&self) -> Option<&R> {
        self.held.as_ref()
    }

    // Every id either side holds, where the two do not agree.
    pub fn between<I: Clone + Ord>(
        mut rebuilt: BTreeMap<I, R>,
        mut held: BTreeMap<I, R>,
    ) -> Vec<Self> {
        let ids: BTreeSet<I> = rebuilt.keys().chain(held.keys()).cloned().collect();
        let pairs = ids.iter().map(|id| Self::new(rebuilt.remove(id), held.remove(id)));
        pairs.filter(|pair| pair.rebuilt != pair.held).collect()
    }
}

// What an audit of one account found: nothing, where every record reads and the log says what the engine holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditFindings {
    unread: Vec<CodecError>,
    workouts: Vec<Difference<WorkoutRow>>,
    sets: Vec<Difference<LoggedSet>>,
}

impl AuditFindings {
    pub fn new(
        unread: Vec<CodecError>,
        workouts: Vec<Difference<WorkoutRow>>,
        sets: Vec<Difference<LoggedSet>>,
    ) -> Self {
        Self {
            unread,
            workouts,
            sets,
        }
    }

    // The alive records gym does not read, each of which would refuse its person's next write about it.
    pub fn unread(&self) -> &[CodecError] {
        &self.unread
    }

    pub fn workouts(&self) -> &[Difference<WorkoutRow>] {
        &self.workouts
    }

    pub fn sets(&self) -> &[Difference<LoggedSet>] {
        &self.sets
    }

    pub fn is_empty(&self) -> bool {
        self.unread.is_empty() && self.workouts.is_empty() && self.sets.is_empty()
    }
}

// Reads every alive record of an account, and compares `gym.sessions` and `gym.sets` with what those records make them.
pub struct LogAudit<W, S> {
    declarations: Arc<Declarations>,
    workouts: W,
    sets: S,
}

impl<W, S> LogAudit<W, S> {
    pub fn new(declarations: Arc<Declarations>, workouts: W, sets: S) -> Self {
        Self {
            declarations,
            workouts,
            sets,
        }
    }

    pub async fn run<R>(
        &self,
        account: &AccountId,
        read: &mut R,
    ) -> Result<AuditFindings, StoreFault>
    where
        R: ReadTransaction,
        W: WorkoutTable<R>,
        S: SetTable<R>,
    {
        let scope = self.declarations.account_scope(account);
        let mut unread: Vec<CodecError> = Vec::new();
        let mut workouts: BTreeMap<WorkoutId, WorkoutRow> = BTreeMap::new();
        let mut sets: BTreeMap<SetId, LoggedSet> = BTreeMap::new();

        for &gym_type in GymType::ALL {
            let rows = read.find_rows(&scope, self.declarations.type_decl(gym_type)).await?;
            for row in rows.iter().filter(|row| row.record().is_alive()) {
                let record = StoredRecord::new(&self.declarations, &scope, row);
                let decoded = match gym_type {
                    GymType::Workout => WorkoutRow::decode(&record).map(|workout| {
                        workouts.insert(workout.id().clone(), workout);
                    }),
                    GymType::Set => NotedSet::decode(&record).map(|noted| {
                        sets.insert(noted.set().id().clone(), noted.set().clone());
                    }),
                    GymType::Routine => Routine::decode(&record).map(drop),
                    GymType::RoutineCreation => RoutineCreation::decode(&record).map(drop),
                    GymType::Movement => OwnMovement::decode(&record).map(drop),
                    GymType::MovementOverride => MovementOverride::decode(&record).map(drop),
                    GymType::Note => Note::decode(&record).map(drop),
                    GymType::WeighIn => WeighIn::decode(&record).map(drop),
                    GymType::Preferences => Preferences::decode(&record).map(drop),
                    GymType::RoutineProposal => RoutineProposal::decode(&record).map(drop),
                    GymType::WorkoutProposal => WorkoutProposal::decode(&record).map(drop),
                    GymType::Thread => Thread::decode(&record).map(drop),
                    GymType::Message => Message::decode(&record).map(drop),
                };
                unread.extend(decoded.err());
            }
        }

        let held = self.workouts.find_all(read, account).await?;
        let held = held.into_iter().map(|row| (row.id().clone(), row)).collect();
        let workouts = Difference::between(workouts, held);

        let held = self.sets.find_all(read, account).await?;
        let held = held.into_iter().map(|row| (row.id().clone(), row)).collect();
        let sets = Difference::between(sets, held);

        Ok(AuditFindings::new(unread, workouts, sets))
    }

    // The rows to fill a log table with, from the records that are alive; one that does not read stops it.
    pub async fn rebuild<G: GymRecord, R: ReadTransaction>(
        &self,
        account: &AccountId,
        read: &mut R,
    ) -> Result<Vec<G>, StoreFault> {
        let gym_type: GymType = G::TYPE;
        let scope = self.declarations.account_scope(account);
        let rows = read.find_rows(&scope, self.declarations.type_decl(gym_type)).await?;

        let mut rebuilt = Vec::with_capacity(rows.len());
        for row in rows.iter().filter(|row| row.record().is_alive()) {
            rebuilt.push(G::decode(&StoredRecord::new(
                &self.declarations,
                &scope,
                row,
            ))?);
        }
        Ok(rebuilt)
    }
}
