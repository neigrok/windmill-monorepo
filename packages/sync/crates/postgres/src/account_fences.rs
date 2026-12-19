use sqlx::PgConnection;
use sync_core::digest::AccountMark;
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch, FenceWrite};

use crate::errors::store_fault;

// `sync.account_fences`: each account fenced while the platform links it away, read by a write's BEGIN via `sync.refuse_closed`.
pub struct PgAccountFences<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgAccountFences<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    pub async fn is_fenced(&mut self, account: &AccountId) -> Result<bool, StoreFault> {
        let mark = AccountMark::new(account);

        sqlx::query_scalar("select exists (select from sync.account_fences where mark = $1)")
            .bind(mark.bytes().as_slice())
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // The fences the batch raises kept once however often raised, then those it releases gone.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        let mut raised = Vec::new();
        let mut released = Vec::new();
        for (account, write) in batch.fences() {
            let mark = AccountMark::new(account).bytes().to_vec();
            match write {
                FenceWrite::Raise => raised.push(mark),
                FenceWrite::Release => released.push(mark),
            }
        }

        if !raised.is_empty() {
            sqlx::query(
                "insert into sync.account_fences (mark)
                 select m from unnest($1::bytea[]) as m
                 on conflict (mark) do nothing",
            )
            .bind(raised)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }
        if released.is_empty() {
            return Ok(());
        }

        sqlx::query("delete from sync.account_fences where mark = any($1::bytea[])")
            .bind(released)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
