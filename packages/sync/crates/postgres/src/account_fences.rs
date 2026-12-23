use sqlx::{PgConnection, Row};
use sync_core::digest::AccountMark;
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{AccountFence, Batch, FenceRepository, TableWrite};

use crate::columns::Column;
use crate::errors::store_fault;

// `sync.account_fences`: each account's fence at its order, standing or released, read via `sync.account_state`.
pub struct PgAccountFences<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgAccountFences<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // The fences the batch keeps put over those they replace, then those it ends gone: one statement each.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        let mut marks = Vec::new();
        let mut orders = Vec::new();
        let mut standings = Vec::new();
        let mut ended = Vec::new();
        for (account, write) in batch.fences() {
            let mark = AccountMark::new(account).bytes().to_vec();
            match write {
                TableWrite::Put(fence) => {
                    marks.push(mark);
                    orders.push(fence.order().get().cast_signed());
                    standings.push(fence.is_standing());
                }
                TableWrite::Delete => ended.push(mark),
            }
        }

        if !marks.is_empty() {
            sqlx::query(
                "insert into sync.account_fences (mark, fence_order, standing)
                 select * from unnest($1::bytea[], $2::bigint[], $3::boolean[])
                 on conflict (mark) do update set fence_order = excluded.fence_order, standing = excluded.standing",
            )
            .bind(marks)
            .bind(orders)
            .bind(standings)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }
        if ended.is_empty() {
            return Ok(());
        }

        sqlx::query("delete from sync.account_fences where mark = any($1::bytea[])")
            .bind(ended)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl FenceRepository for PgAccountFences<'_> {
    async fn find(&mut self, account: &AccountId) -> Result<Option<AccountFence>, StoreFault> {
        let mark = AccountMark::new(account);

        let row =
            sqlx::query("select fence_order, standing from sync.account_fences where mark = $1")
                .bind(mark.bytes().as_slice())
                .fetch_optional(&mut *self.connection)
                .await
                .map_err(store_fault)?;
        let Some(row) = row else {
            return Ok(None);
        };

        let order: i64 = row.try_get("fence_order").map_err(store_fault)?;
        let standing: bool = row.try_get("standing").map_err(store_fault)?;
        let order = Column::new("sync.account_fences.fence_order").fence_order(order)?;
        Ok(Some(AccountFence::new(account.clone(), order, standing)))
    }
}
