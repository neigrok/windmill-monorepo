use std::collections::{BTreeMap, BTreeSet};

use binding::log_tables::{SetTable, WorkoutRow, WorkoutTable};
use binding::receipts::{Receipt, ReceiptKind, ReceiptTable};
use binding::share_tables::LogShareTable;
use product_gym::ids::{LogShareId, MovementId, SetId, WorkoutId};
use product_gym::reads::history::{HistoryWorkout, PageCursor, PageLimit};
use product_gym::share::{LogShare, ShareToken};
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedSet, Span};
use sync_core::id::AccountId;
use sync_memory::store::{MemoryProductStorage, MemoryRead};
use sync_server::errors::StoreFault;

use crate::section::GymSection;

// What the memory store hands a table: its section, to write in an admission and to read in a snapshot.
pub trait SectionHandle: Send {
    fn section(&self) -> &GymSection;

    fn section_mut(&mut self) -> &mut GymSection;
}

impl SectionHandle for MemoryProductStorage<GymSection> {
    fn section(&self) -> &GymSection {
        self.product()
    }

    fn section_mut(&mut self) -> &mut GymSection {
        self.product_mut()
    }
}

impl SectionHandle for MemoryRead<GymSection> {
    fn section(&self) -> &GymSection {
        self.product()
    }

    fn section_mut(&mut self) -> &mut GymSection {
        unreachable!("a snapshot is read and never written")
    }
}

// Gym's tables over the memory store, a trait each.
pub struct MemoryTables;

impl<H: SectionHandle> WorkoutTable<H> for MemoryTables {
    async fn find_open(
        &self,
        handle: &mut H,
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
        handle: &mut H,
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
        handle: &mut H,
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
        handle: &mut H,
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
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<WorkoutRow>, StoreFault> {
        let rows = handle.section().workouts.iter();
        Ok(rows.filter(|((held, _), _)| held == account).map(|(_, row)| row.clone()).collect())
    }

    async fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        rows: &[WorkoutRow],
    ) -> Result<(), StoreFault> {
        for row in rows {
            let key = (account.clone(), row.id().clone());
            handle.section_mut().workouts.insert(key, row.clone());
        }
        Ok(())
    }

    async fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        ids: &[WorkoutId],
    ) -> Result<(), StoreFault> {
        for id in ids {
            handle.section_mut().workouts.remove(&(account.clone(), id.clone()));
        }
        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        handle.section_mut().workouts.retain(|(held, _), _| held != account);
        Ok(())
    }
}

impl<H: SectionHandle> SetTable<H> for MemoryTables {
    async fn find_by_workouts(
        &self,
        handle: &mut H,
        account: &AccountId,
        workouts: &[WorkoutId],
    ) -> Result<Vec<LoggedSet>, StoreFault> {
        let mut rows = SetTable::find_all(self, handle, account).await?;
        rows.retain(|row| workouts.contains(row.workout()));
        Ok(rows)
    }

    async fn find_workouts_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> Result<BTreeMap<MovementId, BTreeSet<WorkoutId>>, StoreFault> {
        let mut sets = SetTable::find_all(self, handle, account).await?;
        sets.retain(|set| movements.contains(set.movement()));

        let mut workouts: BTreeMap<MovementId, BTreeSet<WorkoutId>> = BTreeMap::new();
        for set in &sets {
            workouts.entry(set.movement().clone()).or_default().insert(set.workout().clone());
        }
        Ok(workouts)
    }

    async fn count_by_movements(
        &self,
        handle: &mut H,
        account: &AccountId,
        movements: &[MovementId],
    ) -> Result<BTreeMap<MovementId, usize>, StoreFault> {
        let mut sets = SetTable::find_all(self, handle, account).await?;
        sets.retain(|set| movements.contains(set.movement()));

        let mut counts = BTreeMap::new();
        for set in &sets {
            *counts.entry(set.movement().clone()).or_default() += 1;
        }
        Ok(counts)
    }

    async fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<LoggedSet>, StoreFault> {
        let rows = handle.section().sets.iter();
        Ok(rows.filter(|((held, _), _)| held == account).map(|(_, row)| row.clone()).collect())
    }

    async fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        sets: &[LoggedSet],
    ) -> Result<(), StoreFault> {
        for set in sets {
            let key = (account.clone(), set.id().clone());
            handle.section_mut().sets.insert(key, set.clone());
        }
        Ok(())
    }

    async fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        ids: &[SetId],
    ) -> Result<(), StoreFault> {
        for id in ids {
            handle.section_mut().sets.remove(&(account.clone(), id.clone()));
        }
        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        handle.section_mut().sets.retain(|(held, _), _| held != account);
        Ok(())
    }
}

impl<H: SectionHandle> ReceiptTable<H> for MemoryTables {
    async fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        kind: ReceiptKind,
        id: &str,
    ) -> Result<Option<Receipt>, StoreFault> {
        let key = (account.clone(), kind, Box::from(id));
        Ok(handle.section().receipts.get(&key).cloned())
    }

    async fn add(
        &self,
        handle: &mut H,
        account: &AccountId,
        receipts: &[Receipt],
    ) -> Result<(), StoreFault> {
        for receipt in receipts {
            let key = (account.clone(), receipt.kind(), receipt.id().into());
            handle.section_mut().receipts.entry(key).or_insert_with(|| receipt.clone());
        }
        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        handle.section_mut().receipts.retain(|(held, _, _), _| held != account);
        Ok(())
    }
}

// A corpus state names no link to a log, and no write the engine admits makes one.
impl<H: SectionHandle> LogShareTable<H> for MemoryTables {
    async fn find(
        &self,
        _handle: &mut H,
        _account: &AccountId,
        _id: &LogShareId,
    ) -> Result<Option<LogShare>, StoreFault> {
        Ok(None)
    }

    async fn find_live(
        &self,
        _handle: &mut H,
        _account: &AccountId,
        _now: EpochMillis,
        _limit: PageLimit,
        _offset: u32,
    ) -> Result<Vec<LogShare>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_by_token(
        &self,
        _handle: &mut H,
        _token: &ShareToken,
    ) -> Result<Option<(AccountId, LogShare)>, StoreFault> {
        Ok(None)
    }

    async fn find_all(
        &self,
        _handle: &mut H,
        _account: &AccountId,
    ) -> Result<Vec<LogShare>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_frozen(
        &self,
        _handle: &mut H,
        _account: &AccountId,
        _id: &LogShareId,
    ) -> Result<Vec<HistoryWorkout>, StoreFault> {
        Ok(Vec::new())
    }

    async fn add(
        &self,
        _handle: &mut H,
        _account: &AccountId,
        _share: &LogShare,
        _frozen: &[HistoryWorkout],
    ) -> Result<(), StoreFault> {
        unreachable!("no write the engine admits makes a link")
    }

    async fn revoke(
        &self,
        _handle: &mut H,
        _account: &AccountId,
        _id: &LogShareId,
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn remove_lapsed(
        &self,
        _handle: &mut H,
        _account: &AccountId,
        _now: EpochMillis,
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn erase(&self, _handle: &mut H, _account: &AccountId) -> Result<(), StoreFault> {
        Ok(())
    }
}
