use binding::echo_tables::{EchoPageTable, SpanTable};
use echoes::batch::Reopening;
use echoes::echo_page::EchoPage;
use echoes::ids::{AccountId, Version};
use pages::clock::EpochMillis;
use pages::day::Day;
use sync_memory::store::MemoryProductStorage;
use sync_server::errors::StoreFault;

use crate::section::JournalSection;

// Echoes' tables over the memory store, where nothing cuts a page into passages.
pub struct MemoryTables;

impl EchoPageTable<MemoryProductStorage<JournalSection>> for MemoryTables {
    async fn lock(
        &self,
        handle: &mut MemoryProductStorage<JournalSection>,
        account: &AccountId,
        days: &[Day],
    ) -> Result<Vec<EchoPage>, StoreFault> {
        let pages = &handle.product().pages;
        Ok(days.iter().filter_map(|day| pages.get(&(account.clone(), *day)).cloned()).collect())
    }

    async fn save(
        &self,
        handle: &mut MemoryProductStorage<JournalSection>,
        pages: &[EchoPage],
    ) -> Result<(), StoreFault> {
        for page in pages {
            let saved = EchoPage::held(
                page.account().clone(),
                page.day(),
                *page.content(),
                page.derivation(),
                Version::new(page.version().value() + 1),
            );
            let saved = saved.with_record(
                page.cut().cloned(),
                page.derived().cloned(),
                page.judged().clone(),
                page.attempts(),
                page.unanswered(),
            );

            let key = (page.account().clone(), page.day());
            handle.product_mut().pages.insert(key, saved);
        }
        Ok(())
    }

    async fn reopen_later(
        &self,
        handle: &mut MemoryProductStorage<JournalSection>,
        account: &AccountId,
        day: Day,
        now: EpochMillis,
    ) -> Result<(), StoreFault> {
        let later = Reopening::Later { day, now };
        let pages = handle.product().pages.values().filter(|page| page.account() == account);
        let reopened: Vec<EchoPage> = pages.filter_map(|page| later.apply(page.clone())).collect();

        self.save(handle, &reopened).await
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

impl SpanTable<MemoryProductStorage<JournalSection>> for MemoryTables {
    async fn clear(
        &self,
        _handle: &mut MemoryProductStorage<JournalSection>,
        _account: &AccountId,
        _days: &[Day],
    ) -> Result<(), StoreFault> {
        Ok(())
    }
}
