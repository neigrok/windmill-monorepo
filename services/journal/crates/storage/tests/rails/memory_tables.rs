use echoes::batch::{EchoBatch, PageLocks};
use echoes::echo_account::EchoAccount;
use echoes::echo_page::EchoPage;
use echoes::errors::{BatchError, OptimisticLockingError};
use echoes::ids::{AccountId, Version};
use echoes::ports::{BatchWriter, EchoAccountRepository};
use product_journal::clock::EpochMillis;
use sync_memory::store::MemoryProductStorage;
use sync_server::errors::StoreFault;

use crate::section::JournalSection;

// Echoes' tables over the memory store, where nobody was asked about Echoes and nothing cuts a page into passages.
pub struct MemoryTables;

impl EchoAccountRepository<MemoryProductStorage<JournalSection>> for MemoryTables {
    type Fault = StoreFault;

    async fn find_account(
        &self,
        _handle: &mut MemoryProductStorage<JournalSection>,
        _account: &AccountId,
    ) -> Result<Option<EchoAccount>, StoreFault> {
        Ok(None)
    }

    async fn find_waiting(
        &self,
        _handle: &mut MemoryProductStorage<JournalSection>,
        _now: EpochMillis,
        _offset: usize,
        _limit: usize,
    ) -> Result<Vec<EchoAccount>, StoreFault> {
        Ok(vec![])
    }

    async fn find_paid_at(
        &self,
        _handle: &mut MemoryProductStorage<JournalSection>,
    ) -> Result<EpochMillis, StoreFault> {
        Ok(EpochMillis::new(0))
    }
}

impl BatchWriter<MemoryProductStorage<JournalSection>> for MemoryTables {
    type Fault = StoreFault;

    async fn lock_pages(
        &self,
        handle: &mut MemoryProductStorage<JournalSection>,
        account: &AccountId,
        locks: &PageLocks,
    ) -> Result<Vec<EchoPage>, StoreFault> {
        let pages = handle.product().pages.values().filter(|page| page.account() == account);
        let named = pages.filter(|page| {
            let is_past = locks.all_from().is_some_and(|from| from <= page.day());
            is_past || locks.days().contains(&page.day())
        });

        Ok(named.cloned().collect())
    }

    async fn write(
        &self,
        handle: &mut MemoryProductStorage<JournalSection>,
        batch: &EchoBatch,
    ) -> Result<(), BatchError<StoreFault>> {
        for (account, locks) in &batch.locks() {
            let held = self.lock_pages(handle, account, locks).await.map_err(BatchError::Fault)?;

            for page in batch.saved_pages(account, held) {
                let pages = &mut handle.product_mut().pages;
                let key = (account.clone(), page.day());
                if pages.get(&key).map_or(Version::UNSTORED, EchoPage::version) != page.version() {
                    return Err(BatchError::Conflict(OptimisticLockingError::Page {
                        account: account.clone(),
                        day: page.day(),
                        loaded: page.version(),
                    }));
                }

                let moved = Version::new(page.version().value() + 1);
                pages.insert(key, JournalSection::at_version(&page, moved));
            }
        }
        Ok(())
    }

    async fn erase(
        &self,
        handle: &mut MemoryProductStorage<JournalSection>,
        account: &AccountId,
    ) -> Result<(), StoreFault> {
        handle.product_mut().pages.retain(|(held, _), _| held != account);
        Ok(())
    }
}
