use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use domain::ids::{SetId, WorkoutId};
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;
use sync_server::ports::store::ReadTransaction;

use crate::declarations::{Declarations, GymType};
use crate::log_tables::{SetRow, SetTable, WorkoutRow, WorkoutTable};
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

// What an audit of one account found: nothing, where the log says what the engine holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditFindings {
    workouts: Vec<Difference<WorkoutRow>>,
    sets: Vec<Difference<SetRow>>,
}

impl AuditFindings {
    pub fn new(workouts: Vec<Difference<WorkoutRow>>, sets: Vec<Difference<SetRow>>) -> Self {
        Self { workouts, sets }
    }

    pub fn workouts(&self) -> &[Difference<WorkoutRow>] {
        &self.workouts
    }

    pub fn sets(&self) -> &[Difference<SetRow>] {
        &self.sets
    }

    pub fn is_empty(&self) -> bool {
        self.workouts.is_empty() && self.sets.is_empty()
    }
}

// Rebuilds an account's `gym.sessions` and `gym.sets` from the engine's rows, in one read, and compares them.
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
        let rebuilt = self.rebuild::<WorkoutRow, R>(account, read).await?;
        let held = self.workouts.find_all(read, account).await?;
        let rebuilt: BTreeMap<WorkoutId, WorkoutRow> =
            rebuilt.into_iter().map(|row| (row.id().clone(), row)).collect();
        let held = held.into_iter().map(|row| (row.id().clone(), row)).collect();
        let workouts = Difference::between(rebuilt, held);

        let rebuilt = self.rebuild::<SetRow, R>(account, read).await?;
        let held = self.sets.find_all(read, account).await?;
        let rebuilt: BTreeMap<SetId, SetRow> =
            rebuilt.into_iter().map(|row| (row.id().clone(), row)).collect();
        let held = held.into_iter().map(|row| (row.id().clone(), row)).collect();
        let sets = Difference::between(rebuilt, held);

        Ok(AuditFindings::new(workouts, sets))
    }

    // The rows a log table would hold had it been written today, from the records that are alive.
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
