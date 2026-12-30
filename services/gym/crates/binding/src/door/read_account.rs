use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;

use product_gym::ids::{MovementId, WorkoutId};
use product_gym::movement::{Movements, Seeds};
use product_gym::reads::history::PageCursor;
use product_gym::workout::{LoggedSet, LoggedWorkout, NotedSet, NotedWorkout, Workout};
use sync_core::id::{AccountId, RecordId};
use sync_core::row::Row;
use sync_server::errors::StoreFault;
use sync_server::ports::store::ReadTransaction;

use crate::declarations::Declarations;
use crate::log_tables::{SetTable, WorkoutTable};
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

    // Workouts with all their sets and what was noted of them, in the order they are asked for.
    fn find_workouts(
        &mut self,
        ids: &[WorkoutId],
    ) -> impl Future<Output = Result<Vec<NotedWorkout>, StoreFault>> + Send;

    // The newest workouts the cursor is after, newest first.
    fn find_page(
        &mut self,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> impl Future<Output = Result<Vec<LoggedWorkout>, StoreFault>> + Send;

    // The last finished workout of each of these movements, with its sets of them alone.
    fn find_last_trained(
        &mut self,
        movements: &[MovementId],
    ) -> impl Future<Output = Result<Vec<NotedWorkout>, StoreFault>> + Send;

    // Every workout with all its sets.
    fn find_log(&mut self) -> impl Future<Output = Result<Vec<LoggedWorkout>, StoreFault>> + Send;
}

// What every read works with: the log counts the sets of gym's own table, and all else is read as the engine holds it.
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
    pub fn new(desk: &'a ReadDesk<W, S>, account: AccountId, read: &'a mut R) -> Self {
        Self {
            desk,
            account,
            read,
        }
    }

    pub fn records<G: GymRecord>(&self, rows: &[Row]) -> Result<Vec<G>, StoreFault> {
        let scope = self.desk.declarations.account_scope(&self.account);

        let alive = rows.iter().filter(|row| row.record().is_alive());
        let records = alive
            .map(|row| G::decode(&StoredRecord::new(&self.desk.declarations, &scope, row)))
            .collect::<Result<Vec<G>, _>>()?;
        Ok(records)
    }

    // The workouts under these ids, in the ids' order.
    pub async fn find_in_order(&mut self, ids: &[WorkoutId]) -> Result<Vec<Workout>, StoreFault> {
        let named: Vec<&str> = ids.iter().map(WorkoutId::as_str).collect();
        let found: Vec<Workout> = self.find_by_ids(&named).await?;

        let mut workouts: BTreeMap<WorkoutId, Workout> =
            found.into_iter().map(|workout| (workout.id().clone(), workout)).collect();
        Ok(ids.iter().filter_map(|id| workouts.remove(id)).collect())
    }

    // The workouts these sets were logged into, joined in memory: no table reads its neighbour's.
    pub async fn find_noted(
        &mut self,
        ids: &[WorkoutId],
        logged: &[LoggedSet],
    ) -> Result<Vec<NotedWorkout>, StoreFault> {
        let workouts = self.find_in_order(ids).await?;

        let set_ids: Vec<&str> = logged.iter().map(|set| set.id().as_str()).collect();
        let found: Vec<NotedSet> = self.find_by_ids(&set_ids).await?;
        let mut sets: BTreeMap<WorkoutId, Vec<NotedSet>> = BTreeMap::new();
        for noted in found {
            sets.entry(noted.set().workout().clone()).or_default().push(noted);
        }

        let noted = workouts.into_iter().map(|workout| {
            let own_sets = sets.remove(workout.id()).unwrap_or_default();
            NotedWorkout::new(workout, own_sets)
        });
        Ok(noted.collect())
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

    async fn find_workouts(&mut self, ids: &[WorkoutId]) -> Result<Vec<NotedWorkout>, StoreFault> {
        let logged = self.desk.sets.find_by_workouts(self.read, &self.account, ids).await?;
        self.find_noted(ids, &logged).await
    }

    async fn find_page(
        &mut self,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let ids = self.desk.workouts.find_page(self.read, &self.account, cursor, count).await?;
        let workouts = self.find_in_order(&ids).await?;
        let sets = self.desk.sets.find_by_workouts(self.read, &self.account, &ids).await?;

        Ok(LoggedWorkout::all(workouts, sets))
    }

    async fn find_last_trained(
        &mut self,
        movements: &[MovementId],
    ) -> Result<Vec<NotedWorkout>, StoreFault> {
        let ReadDesk { workouts, sets, .. } = self.desk;
        let trained = sets.find_workouts_by_movements(self.read, &self.account, movements).await?;

        let holding: BTreeSet<&WorkoutId> = trained.values().flatten().collect();
        let holding: Vec<WorkoutId> = holding.into_iter().cloned().collect();
        let newest_first = workouts.find_finished(self.read, &self.account, &holding).await?;

        let last: BTreeSet<&WorkoutId> = trained
            .values()
            .filter_map(|holding| newest_first.iter().find(|workout| holding.contains(workout)))
            .collect();
        let last: Vec<WorkoutId> = last.into_iter().cloned().collect();
        let mut logged = sets.find_by_workouts(self.read, &self.account, &last).await?;
        logged.retain(|set| movements.contains(set.movement()));

        self.find_noted(&last, &logged).await
    }

    async fn find_log(&mut self) -> Result<Vec<LoggedWorkout>, StoreFault> {
        let workouts = self.find_all().await?;
        let sets = self.desk.sets.find_all(self.read, &self.account).await?;

        Ok(LoggedWorkout::all(workouts, sets))
    }
}
