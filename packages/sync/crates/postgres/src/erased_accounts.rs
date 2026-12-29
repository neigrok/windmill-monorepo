use std::collections::BTreeSet;

use sqlx::PgConnection;
use sync_core::digest::AccountMark;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Batch;

use crate::columns::Column;
use crate::errors::store_fault;

// `sync.erased_accounts`: each erased account's mark, kept for good, read by a write's BEGIN via `sync.refuse_closed`.
pub struct PgErasedAccounts<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgErasedAccounts<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    pub async fn find_all(&mut self) -> Result<BTreeSet<AccountMark>, StoreFault> {
        let marks: Vec<Vec<u8>> = sqlx::query_scalar("select mark from sync.erased_accounts")
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        let mut erased = BTreeSet::new();
        for mark in &marks {
            erased.insert(Column::new("sync.erased_accounts.mark").account_mark(mark)?);
        }
        Ok(erased)
    }

    // The mark of each account the batch erases, kept once however often it is erased.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.erasures().is_empty() {
            return Ok(());
        }

        let marks: Vec<Vec<u8>> = batch
            .erasures()
            .iter()
            .map(|account| AccountMark::new(account).bytes().to_vec())
            .collect();
        sqlx::query(
            "insert into sync.erased_accounts (mark)
             select m from unnest($1::bytea[]) as m
             on conflict (mark) do nothing",
        )
        .bind(marks)
        .execute(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }
}
