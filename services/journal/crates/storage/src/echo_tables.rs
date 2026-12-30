use echoes::batch::{EchoBatch, PageLocks};
use echoes::echo_page::EchoPage;
use echoes::errors::BatchError;
use echoes::ids::AccountId;
use echoes::ports::BatchWriter;
use product_journal::day::Day;
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// Echoes' six tables, each in the file of its name.
#[derive(Clone, Copy, Default)]
pub struct PgEchoTables;

impl PgEchoTables {
    pub fn new() -> PgEchoTables {
        PgEchoTables
    }
}

impl<H: PgHandle> BatchWriter<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn lock_pages(
        &self,
        handle: &mut H,
        account: &AccountId,
        locks: &PageLocks,
    ) -> Result<Vec<EchoPage>, StoreFault> {
        self.find_pages_for_update(handle, account, locks).await
    }

    async fn write(&self, handle: &mut H, batch: &EchoBatch) -> Result<(), BatchError<StoreFault>> {
        for account in batch.accounts().values() {
            self.save_account(handle, account).await?;
        }

        for (account, locks) in &batch.locks() {
            let held = self.find_pages_for_update(handle, account, locks).await;
            let saved = batch.saved_pages(account, held.map_err(BatchError::Fault)?);
            for page in &saved {
                self.save_page(handle, page).await?;
            }

            let uncut = saved.iter().filter(|page| page.cut().is_none());
            let uncut: Vec<Day> = uncut.map(EchoPage::day).collect();
            self.clear_passages(handle, account, &uncut).await.map_err(BatchError::Fault)?;
        }

        for ((account, day), passages) in batch.passages() {
            let replaced = self.replace_passages(handle, account, *day, passages).await;
            replaced.map_err(BatchError::Fault)?;
        }
        for ((account, day), write) in batch.echoes() {
            let written = self.write_echoes(handle, account, *day, write).await;
            written.map_err(BatchError::Fault)?;
        }

        for (account, signals) in batch.signals() {
            let dismissed = self.add_dismissals(handle, account, signals).await;
            dismissed.map_err(BatchError::Fault)?;
            self.add_signals(handle, account, signals).await.map_err(BatchError::Fault)?;
        }
        for (account, day) in batch.forgotten_dismissals() {
            let forgotten = self.clear_dismissals(handle, account, *day).await;
            forgotten.map_err(BatchError::Fault)?;
        }

        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        self.erase_account(handle, account).await?;

        let every_page = PageLocks::new([].into(), Some(Day::FIRST));
        self.find_pages_for_update(handle, account, &every_page).await?;
        self.erase_pages(handle, account).await
    }
}
