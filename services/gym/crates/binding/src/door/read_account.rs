use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;

use domain::ids::{MovementId, WorkoutId};
use domain::movement::{Movements, Seeds};
use domain::reads::history::PageCursor;
use domain::workout::{LoggedSet, LoggedWorkout, Workout};
use sync_core::id::{AccountId, RecordId};
use sync_core::row::Row;
use sync_server::errors::StoreFault;
use sync_server::ports::store::ReadTransaction;

use crate::declarations::Declarations;
use crate::log_tables::{SetRow, SetTable, WorkoutTable};
use crate::records::{GymRecord, StoredRecord};

// An account's gym as one snapshot holds it, dead records left out.
pub trait ReadAccount: Send {
    // Every record of a type an account holds few of.
    fn find_all<G: GymRecord + Send>(
        &mut self,
    ) -> impl Future<Output = Result<Vec<G>, StoreFault>> + Send;

    // The records under these ids, one that names none left out.
    fn find_by_ids<G: GymRecord + Send>(
        &mut self,
        ids: &[&str],
    ) -> impl Future<Output = Result<Vec<G>, StoreFault>> + Send;

    // The seeds, with what the person made of them and beside them.
    fn find_movements(&mut self) -> impl Future<Output = Result<Movements<'_>, StoreFault>> + Send;

    // Workouts with all their sets, in the order they are asked for.
    fn find_workouts(
        &mut self,
        ids: &[WorkoutId],
    ) -> impl Future<Output = Result<Vec<LoggedWorkout>, StoreFault>> + Send;

    // The newest workouts the cursor is after, newest first.
    fn find_page(
        &mut self,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> impl Future<Output = Result<Vec<LoggedWorkout>, StoreFault>> + Send;

    // The workouts that hold these movements, each with its sets of them alone.
    fn find_trained(
        &mut self,
        movements: &[MovementId],
    ) -> impl Future<Output = Result<Vec<LoggedWorkout>, StoreFault>> + Send;

    // Every workout with all its sets.
    fn find_log(&mut self) -> impl Future<Output = Result<Vec<LoggedWorkout>, StoreFault>> + Send;
}

// What every read works with: the log's tables say which records, and the engine's rows what they are.
pub struct ReadDesk<W, S> {
    declarations: Arc<Declarations>,
    seeds: Arc<Seeds>,
    workouts: Arc<W>,
    sets: Arc<S>,
}

impl<W, S> ReadDesk<W, S> {
    pub fn new(
        declarations: Arc<Declarations>,
        seeds: Arc<Seeds>,
        workouts: Arc<W>,
        sets: Arc<S>,
    ) -> Self {
        Self {
            declarations,
            seeds,
            workouts,
            sets,
        }
    }
}

pub struct SnapshotAccount<'a, R, W, S> {
    desk: &'a ReadDesk<W, S>,
    account: AccountId,
    read: &'a mut R,
}

impl<'a, R, W, S> SnapshotAccount<'a, R, W, S>
where
    R: ReadTransaction,
    W: WorkoutTable<R>,
    S: SetTable<R>,
{
    pub fn new(
        desk: &'a ReadDesk<W, S>,
        account: &domain::ids::AccountId,
        read: &'a mut R,
    ) -> Result<Self, StoreFault> {
        Ok(Self {
            desk,
            account: Declarations::engine_account(account)?,
            read,
        })
    }

    pub fn records<G: GymRecord>(&self, rows: &[Row]) -> Result<Vec<G>, StoreFault> {
        let scope = self.desk.declarations.account_scope(&self.account);

        let alive = rows.iter().filter(|row| row.record().is_alive());
        let records = alive
            .map(|row| G::decode(&StoredRecord::new(&self.desk.declarations, &scope, row)))
            .collect::<Result<Vec<G>, _>>()?;
        Ok(records)
    }

    // The workouts these sets were logged into, joined in memory: no table reads its neighbour's.
    pub async fn find_logged(
        &mut self,
        ids: &[WorkoutId],
        set_rows: &[SetRow],
    ) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let workout_ids: Vec<&str> = ids.iter().map(WorkoutId::as_str).collect();
        let workouts: Vec<Workout> = self.find_by_ids(&workout_ids).await?;
        let mut workouts: BTreeMap<WorkoutId, Workout> =
            workouts.into_iter().map(|workout| (workout.id().clone(), workout)).collect();

        let set_ids: Vec<&str> = set_rows.iter().map(|set| set.id().as_str()).collect();
        let found: Vec<LoggedSet> = self.find_by_ids(&set_ids).await?;
        let mut sets: BTreeMap<WorkoutId, Vec<LoggedSet>> = BTreeMap::new();
        for set in found {
            sets.entry(set.workout().clone()).or_default().push(set);
        }

        let logged = ids.iter().filter_map(|id| {
            let workout = workouts.remove(id)?;
            Some(LoggedWorkout::new(
                workout,
                sets.remove(id).unwrap_or_default(),
            ))
        });
        Ok(logged.collect())
    }
}

impl<R, W, S> ReadAccount for SnapshotAccount<'_, R, W, S>
where
    R: ReadTransaction,
    W: WorkoutTable<R>,
    S: SetTable<R>,
{
    async fn find_all<G: GymRecord + Send>(&mut self) -> Result<Vec<G>, StoreFault> {
        let scope = self.desk.declarations.account_scope(&self.account);
        let type_decl = self.desk.declarations.type_decl(G::TYPE);
        let rows = self.read.find_rows(&scope, type_decl).await?;

        self.records(&rows)
    }

    async fn find_by_ids<G: GymRecord + Send>(
        &mut self,
        ids: &[&str],
    ) -> Result<Vec<G>, StoreFault> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let scope = self.desk.declarations.account_scope(&self.account);
        let type_decl = self.desk.declarations.type_decl(G::TYPE);
        let ids: Vec<RecordId> = ids.iter().map(|id| RecordId::named(id)).collect();
        let rows = self.read.find_rows_by_ids(&scope, type_decl, &ids).await?;

        self.records(&rows)
    }

    async fn find_movements(&mut self) -> Result<Movements<'_>, StoreFault> {
        let own = self.find_all().await?;
        let overrides = self.find_all().await?;
        Ok(Movements::new(&self.desk.seeds, own, overrides))
    }

    async fn find_workouts(&mut self, ids: &[WorkoutId]) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let set_rows = self.desk.sets.find_by_workouts(self.read, &self.account, ids).await?;
        self.find_logged(ids, &set_rows).await
    }

    async fn find_page(
        &mut self,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let ids = self.desk.workouts.find_page(self.read, &self.account, cursor, count).await?;
        self.find_workouts(&ids).await
    }

    async fn find_trained(
        &mut self,
        movements: &[MovementId],
    ) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let set_rows =
            self.desk.sets.find_by_movements(self.read, &self.account, movements).await?;

        let ids: BTreeSet<&WorkoutId> = set_rows.iter().map(SetRow::workout).collect();
        let ids: Vec<WorkoutId> = ids.into_iter().cloned().collect();
        self.find_logged(&ids, &set_rows).await
    }

    async fn find_log(&mut self) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let workouts: Vec<Workout> = self.find_all().await?;
        let mut sets: BTreeMap<WorkoutId, Vec<LoggedSet>> = BTreeMap::new();
        for set in self.find_all::<LoggedSet>().await? {
            sets.entry(set.workout().clone()).or_default().push(set);
        }

        let logged = workouts.into_iter().map(|workout| {
            let own_sets = sets.remove(workout.id()).unwrap_or_default();
            LoggedWorkout::new(workout, own_sets)
        });
        Ok(logged.collect())
    }
}
