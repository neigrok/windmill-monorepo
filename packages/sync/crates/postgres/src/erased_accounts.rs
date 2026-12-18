use std::collections::BTreeSet;

use sqlx::PgConnection;
use sync_core::digest::AccountMark;
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Batch;

use crate::columns::Column;
use crate::errors::store_fault;

// The accounts erased, in `sync.erased_accounts`, each kept for good as its mark: the SHA-256 of its id,
// which names nobody to whoever lacks the id. A write's BEGIN reads it through `sync.refuse_erased`.
pub struct PgErasedAccounts<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgErasedAccounts<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    pub async fn is_erased(&mut self, account: &AccountId) -> Result<bool, StoreFault> {
        let mark = AccountMark::new(account);

        sqlx::query_scalar("select exists (select from sync.erased_accounts where mark = $1)")
            .bind(mark.bytes().as_slice())
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // Every mark the store keeps, as an import holds each account it reads to them.
    pub async fn find_all(&mut self) -> Result<BTreeSet<AccountMark>, StoreFault> {
        let marks: Vec<Vec<u8>> = sqlx::query_scalar("select mark from sync.erased_accounts")
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        let column = Column::new("sync.erased_accounts.mark");
        let marks = marks.iter().map(|mark| column.account_mark(mark).map_err(StoreFault::from));
        marks.collect()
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
