use std::collections::{BTreeMap, BTreeSet};

use gym_service::log_tables::{SetTable, WorkoutRow, WorkoutTable};
use gym_service::receipts::{Receipt, ReceiptKind, ReceiptTable};
use gym_service::share_tables::LogShareTable;
use product_gym::ids::{LogShareId, MovementId, SetId, WorkoutId};
use product_gym::reads::history::{HistoryWorkout, PageCursor, PageLimit};
use product_gym::share::{LogShare, ShareToken};
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedSet, Span};
use sync_core::id::AccountId;
use sync_memory::store::MemoryProductStorage;
use sync_server::errors::StoreFault;

// What gym's service decides by beside the rails: which workout is open, which one another crosses, and what it has answered.
#[derive(Clone, Debug, Default)]
pub struct GymLog {
    workouts: BTreeMap<(AccountId, WorkoutId), WorkoutRow>,
    receipts: BTreeMap<(AccountId, ReceiptKind, Box<str>), Receipt>,
}

// Gym's tables in memory, those that a sync reads.
#[derive(Clone, Copy, Debug)]
pub struct GymTables;

impl WorkoutTable<MemoryProductStorage<GymLog>> for GymTables {
    async fn find_open(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        let rows = WorkoutTable::find_all(self, handle, account).await?;
        Ok(rows
            .iter()
            .filter(|row| row.finished_at().is_none())
            .map(|row| row.id().clone())
            .collect())
    }

    async fn find_first_crossed(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        span: Span,
        own: &WorkoutId,
    ) -> Result<Option<WorkoutId>, StoreFault> {
        let rows = WorkoutTable::find_all(self, handle, account).await?;
        let crossed = rows.iter().filter(|row| row.id() != own).filter(|row| {
            let finished_at = row.finished_at();
            finished_at.is_some_and(|at| span.crosses(&Span::new(row.started_at(), at)))
        });
        Ok(crossed.min_by_key(|row| (row.started_at(), row.id())).map(|row| row.id().clone()))
    }

    async fn find_page(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        cursor: Option<&PageCursor>,
        count: usize,
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        let mut rows = WorkoutTable::find_all(self, handle, account).await?;
        rows.retain(|row| {
            cursor.is_none_or(|cursor| {
                (row.started_at(), Some(row.id())) < (cursor.at(), cursor.workout())
            })
        });
        rows.sort_by(|left, right| {
            (right.started_at(), right.id()).cmp(&(left.started_at(), left.id()))
        });

        Ok(rows.iter().take(count).map(|row| row.id().clone()).collect())
    }

    async fn find_finished(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        workouts: &[WorkoutId],
    ) -> Result<Vec<WorkoutId>, StoreFault> {
        let mut rows = WorkoutTable::find_all(self, handle, account).await?;
        rows.retain(|row| workouts.contains(row.id()) && row.finished_at().is_some());
        rows.sort_by(|left, right| {
            (right.started_at(), right.id()).cmp(&(left.started_at(), left.id()))
        });

        Ok(rows.iter().map(|row| row.id().clone()).collect())
    }

    async fn find_all(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
    ) -> Result<Vec<WorkoutRow>, StoreFault> {
        let rows = handle.product().workouts.iter();
        Ok(rows.filter(|((held, _), _)| held == account).map(|(_, row)| row.clone()).collect())
    }

    async fn put(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        rows: &[WorkoutRow],
    ) -> Result<(), StoreFault> {
        for row in rows {
            let key = (account.clone(), row.id().clone());
            handle.product_mut().workouts.insert(key, row.clone());
        }
        Ok(())
    }

    async fn remove(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        ids: &[WorkoutId],
    ) -> Result<(), StoreFault> {
        for id in ids {
            handle.product_mut().workouts.remove(&(account.clone(), id.clone()));
        }
        Ok(())
    }

    async fn erase(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
    ) -> Result<(), StoreFault> {
        handle.product_mut().workouts.retain(|(held, _), _| held != account);
        Ok(())
    }
}

impl ReceiptTable<MemoryProductStorage<GymLog>> for GymTables {
    async fn find(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        kind: ReceiptKind,
        id: &str,
    ) -> Result<Option<Receipt>, StoreFault> {
        let key = (account.clone(), kind, Box::from(id));
        Ok(handle.product().receipts.get(&key).cloned())
    }

    async fn add(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
        receipts: &[Receipt],
    ) -> Result<(), StoreFault> {
        for receipt in receipts {
            let key = (account.clone(), receipt.kind(), receipt.id().into());
            handle.product_mut().receipts.entry(key).or_insert_with(|| receipt.clone());
        }
        Ok(())
    }

    async fn erase(
        &self,
        handle: &mut MemoryProductStorage<GymLog>,
        account: &AccountId,
    ) -> Result<(), StoreFault> {
        handle.product_mut().receipts.retain(|(held, _, _), _| held != account);
        Ok(())
    }
}

// No command of the sync reads the sets but through the rails.
impl SetTable<MemoryProductStorage<GymLog>> for GymTables {
    async fn find_by_workouts(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &[WorkoutId],
    ) -> Result<Vec<LoggedSet>, StoreFault> {
        unreachable!("only a door of the service asks for the sets of a workout")
    }

    async fn find_workouts_by_movements(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &[MovementId],
    ) -> Result<BTreeMap<MovementId, BTreeSet<WorkoutId>>, StoreFault> {
        unreachable!("only a door of the service asks for the workouts of a movement")
    }

    async fn count_by_movements(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &[MovementId],
    ) -> Result<BTreeMap<MovementId, usize>, StoreFault> {
        unreachable!("only a door of the service counts the sets of a movement")
    }

    async fn find_all(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
    ) -> Result<Vec<LoggedSet>, StoreFault> {
        unreachable!("only a door of the service asks for every set")
    }

    async fn put(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &[LoggedSet],
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn remove(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &[SetId],
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn erase(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
    ) -> Result<(), StoreFault> {
        Ok(())
    }
}

// No write of a phone makes a link to a log.
impl LogShareTable<MemoryProductStorage<GymLog>> for GymTables {
    async fn find(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &LogShareId,
    ) -> Result<Option<LogShare>, StoreFault> {
        Ok(None)
    }

    async fn find_live(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: EpochMillis,
        _: PageLimit,
        _: u32,
    ) -> Result<Vec<LogShare>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_by_token(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &ShareToken,
    ) -> Result<Option<(AccountId, LogShare)>, StoreFault> {
        Ok(None)
    }

    async fn find_all(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
    ) -> Result<Vec<LogShare>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_frozen(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &LogShareId,
    ) -> Result<Vec<HistoryWorkout>, StoreFault> {
        Ok(Vec::new())
    }

    async fn add(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &LogShare,
        _: &[HistoryWorkout],
    ) -> Result<(), StoreFault> {
        unreachable!("no write the engine admits makes a link")
    }

    async fn revoke(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: &LogShareId,
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn remove_lapsed(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
        _: EpochMillis,
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn erase(
        &self,
        _: &mut MemoryProductStorage<GymLog>,
        _: &AccountId,
    ) -> Result<(), StoreFault> {
        Ok(())
    }
}
