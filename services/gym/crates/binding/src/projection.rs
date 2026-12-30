use std::sync::Arc;

use product_gym::ids::{SetId, WorkoutId};
use product_gym::workout::{LoggedSet, NotedSet};
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};
use sync_core::row::Row;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Change, Committed, Projection, ResolvedPart};

use crate::declarations::{Declarations, GymType};
use crate::errors::CodecError;
use crate::log_tables::{SetTable, WorkoutRow, WorkoutTable};
use crate::receipts::{Receipt, ReceiptTable};
use crate::records::{GymRecord, StoredRecord};
use crate::share_tables::LogShareTable;

// What one admission does to the log's tables: the rows it wrote, the ones that ended, the sets it answers for again.
#[derive(Clone, Debug, PartialEq)]
pub struct LogWrites {
    account: AccountId,
    workouts: Vec<WorkoutRow>,
    ended_workouts: Vec<WorkoutId>,
    sets: Vec<LoggedSet>,
    ended_sets: Vec<SetId>,
    receipts: Vec<Receipt>,
}

impl LogWrites {
    pub fn new(account: &AccountId) -> Self {
        Self {
            account: account.clone(),
            workouts: Vec::new(),
            ended_workouts: Vec::new(),
            sets: Vec::new(),
            ended_sets: Vec::new(),
            receipts: Vec::new(),
        }
    }

    pub fn add_workout(&mut self, stored: Option<WorkoutRow>, joined: Option<WorkoutRow>) {
        match (stored, joined) {
            (stored, Some(joined)) => {
                if stored.as_ref() != Some(&joined) {
                    self.workouts.push(joined);
                }
            }
            (Some(stored), None) => self.ended_workouts.push(stored.id().clone()),
            (None, None) => {}
        }
    }

    pub fn add_set(&mut self, stored: Option<LoggedSet>, joined: Option<LoggedSet>) {
        match (stored, joined) {
            (stored, Some(joined)) => {
                if stored.as_ref() != Some(&joined) {
                    self.sets.push(joined);
                }
            }
            (Some(stored), None) => self.ended_sets.push(stored.id().clone()),
            (None, None) => {}
        }
    }

    pub fn add_receipt(&mut self, noted: &NotedSet) {
        self.receipts.push(Receipt::set(noted));
    }
}

// Gym's read models over the workouts and the sets, and the receipt of every set, written in the admission's commit.
pub struct GymProjection<W, S, C, G> {
    declarations: Arc<Declarations>,
    workouts: Arc<W>,
    sets: Arc<S>,
    receipts: Arc<C>,
    log_shares: Arc<G>,
}

impl<W, S, C, G> GymProjection<W, S, C, G> {
    pub fn new(
        declarations: Arc<Declarations>,
        workouts: Arc<W>,
        sets: Arc<S>,
        receipts: Arc<C>,
        log_shares: Arc<G>,
    ) -> Self {
        Self {
            declarations,
            workouts,
            sets,
            receipts,
            log_shares,
        }
    }

    pub fn log_writes(&self, committed: &Committed) -> Result<LogWrites, CodecError> {
        let mut writes = LogWrites::new(committed.caller());
        for change in committed.changes() {
            match self.declarations.gym_type(change.after().type_decl()) {
                GymType::Workout => {
                    let stored = self.standing::<WorkoutRow>(change, change.before())?;
                    let joined = self.standing::<WorkoutRow>(change, Some(change.after()))?;
                    writes.add_workout(stored, joined);
                }
                GymType::Set => {
                    let stored = self.standing::<LoggedSet>(change, change.before())?;
                    let joined = self.standing::<LoggedSet>(change, Some(change.after()))?;
                    writes.add_set(stored, joined);

                    if change.before().is_none() {
                        let logged = self.standing::<NotedSet>(change, Some(change.after()))?;
                        if let Some(noted) = logged {
                            writes.add_receipt(&noted);
                        }
                    }
                }
                GymType::Routine
                | GymType::RoutineCreation
                | GymType::Movement
                | GymType::MovementOverride
                | GymType::Note
                | GymType::WeighIn
                | GymType::Preferences
                | GymType::RoutineProposal
                | GymType::WorkoutProposal
                | GymType::Thread
                | GymType::Message => {}
            }
        }
        Ok(writes)
    }

    // A record while it is alive; a dead one keeps no row.
    pub fn standing<R: GymRecord>(
        &self,
        change: &Change,
        row: Option<&Row>,
    ) -> Result<Option<R>, CodecError> {
        let Some(row) = row.filter(|row| row.record().is_alive()) else {
            return Ok(None);
        };
        R::decode(&StoredRecord::new(&self.declarations, change.scope(), row)).map(Some)
    }
}

impl<W, S, C, G> ResolvedPart for GymProjection<W, S, C, G> {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.declarations.registry_fingerprint())
    }
}

impl<T, W, S, C, G> Projection<T> for GymProjection<W, S, C, G>
where
    T: Send,
    W: WorkoutTable<T>,
    S: SetTable<T>,
    C: ReceiptTable<T>,
    G: LogShareTable<T>,
{
    type Writes = Result<LogWrites, CodecError>;

    fn project(&self, committed: &Committed) -> Self::Writes {
        self.log_writes(committed)
    }

    async fn write(&self, writes: Self::Writes, storage: &mut T) -> Result<(), StoreFault> {
        let writes = writes?;
        let account = &writes.account;

        self.workouts.put(storage, account, &writes.workouts).await?;
        self.workouts.remove(storage, account, &writes.ended_workouts).await?;
        self.sets.put(storage, account, &writes.sets).await?;
        self.sets.remove(storage, account, &writes.ended_sets).await?;
        self.receipts.add(storage, account, &writes.receipts).await
    }

    async fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut T) -> Result<(), StoreFault> {
        for scope in scopes {
            match scope.place() {
                ScopePlace::Product { account, .. } => {
                    Projection::<T>::account_erased(self, &account, storage).await?;
                }
                ScopePlace::Tree(_) | ScopePlace::Overlay { .. } => {}
            }
        }
        Ok(())
    }

    async fn account_erased(&self, account: &AccountId, storage: &mut T) -> Result<(), StoreFault> {
        self.workouts.erase(storage, account).await?;
        self.sets.erase(storage, account).await?;
        self.receipts.erase(storage, account).await?;
        self.log_shares.erase(storage, account).await
    }
}
