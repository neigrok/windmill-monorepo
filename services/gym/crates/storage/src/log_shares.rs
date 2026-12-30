use binding::share_tables::LogShareTable;
use product_gym::PRODUCT;
use product_gym::ids::LogShareId;
use product_gym::reads::history::{HistoryWorkout, PageLimit};
use product_gym::share::{LogShare, ShareMode, ShareScope, ShareToken};
use product_gym::time::{EpochMillis, Period};
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::frozen_workouts::PgFrozenWorkouts;

// `gym.log_shares`, keyed by the account and the link's id, over the table of what its snapshots froze.
pub struct PgLogShares {
    frozen: PgFrozenWorkouts,
}

impl PgLogShares {
    pub fn new(frozen: PgFrozenWorkouts) -> PgLogShares {
        PgLogShares { frozen }
    }

    pub fn stored_row(row: &PgRow) -> Result<LogShare, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let token: String = row.try_get("token").map_err(store_fault)?;
        let mode: String = row.try_get("mode").map_err(store_fault)?;
        let from_at: Option<i64> = row.try_get("from_at").map_err(store_fault)?;
        let until_at: Option<i64> = row.try_get("until_at").map_err(store_fault)?;
        let created_at: i64 = row.try_get("created_at").map_err(store_fault)?;
        let expires_at: i64 = row.try_get("expires_at").map_err(store_fault)?;
        let is_revoked: bool = row.try_get("is_revoked").map_err(store_fault)?;

        let share_id = LogShareId::new(&id)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.log_shares.id", &id))?;
        let share_mode = ShareMode::all().into_iter().find(|known| known.name() == mode);
        let share_mode = share_mode
            .ok_or_else(|| UnreadColumn::quoted(PRODUCT, "gym.log_shares.mode", &mode))?;
        let scope = match from_at.zip(until_at) {
            Some((from, until)) => {
                let from_at = EpochMillis::new(from.cast_unsigned());
                let period = Period::new(from_at, EpochMillis::new(until.cast_unsigned()));
                let period = period.map_err(|_| {
                    let held = until.to_string();
                    UnreadColumn::quoted(PRODUCT, "gym.log_shares.until_at", &held)
                })?;
                ShareScope::Range(period)
            }
            None => ShareScope::All,
        };

        let share = LogShare::new(
            share_id,
            ShareToken::new(&token),
            share_mode,
            scope,
            EpochMillis::new(created_at.cast_unsigned()),
            EpochMillis::new(expires_at.cast_unsigned()),
        );
        Ok(share.with_revoked(is_revoked))
    }
}

impl<H: PgHandle> LogShareTable<H> for PgLogShares {
    async fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        id: &LogShareId,
    ) -> Result<Option<LogShare>, StoreFault> {
        let found = sqlx::query(
            "select id, token, mode, from_at, until_at, created_at, expires_at, is_revoked
             from gym.log_shares where account = $1 and id = $2",
        )
        .bind(account.as_str())
        .bind(id.as_str())
        .fetch_optional(handle.connection())
        .await
        .map_err(store_fault)?;

        found.as_ref().map(Self::stored_row).transpose()
    }

    async fn find_live(
        &self,
        handle: &mut H,
        account: &AccountId,
        now: EpochMillis,
        limit: PageLimit,
        offset: u32,
    ) -> Result<Vec<LogShare>, StoreFault> {
        let found = sqlx::query(
            "select id, token, mode, from_at, until_at, created_at, expires_at, is_revoked
             from gym.log_shares
             where account = $1 and not is_revoked and expires_at > $2
             order by created_at desc, id limit $3 offset $4",
        )
        .bind(account.as_str())
        .bind(now.millis().cast_signed())
        .bind(limit.count() as i64)
        .bind(i64::from(offset))
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(Self::stored_row).collect()
    }

    async fn find_by_token(
        &self,
        handle: &mut H,
        token: &ShareToken,
    ) -> Result<Option<(AccountId, LogShare)>, StoreFault> {
        let found = sqlx::query(
            "select account, id, token, mode, from_at, until_at, created_at, expires_at, is_revoked
             from gym.log_shares where token = $1",
        )
        .bind(token.as_str())
        .fetch_optional(handle.connection())
        .await
        .map_err(store_fault)?;

        let Some(row) = found else {
            return Ok(None);
        };
        let account: String = row.try_get("account").map_err(store_fault)?;
        let owner = AccountId::new(&account)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "gym.log_shares.account", &account))?;
        Ok(Some((owner, Self::stored_row(&row)?)))
    }

    async fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Vec<LogShare>, StoreFault> {
        let found = sqlx::query(
            "select id, token, mode, from_at, until_at, created_at, expires_at, is_revoked
             from gym.log_shares where account = $1 order by id",
        )
        .bind(account.as_str())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(Self::stored_row).collect()
    }

    async fn find_frozen(
        &self,
        handle: &mut H,
        account: &AccountId,
        id: &LogShareId,
    ) -> Result<Vec<HistoryWorkout>, StoreFault> {
        self.frozen.find_by_share(handle, account, id).await
    }

    async fn add(
        &self,
        handle: &mut H,
        account: &AccountId,
        share: &LogShare,
        frozen: &[HistoryWorkout],
    ) -> Result<(), StoreFault> {
        let period = match share.scope() {
            ShareScope::All => None,
            ShareScope::Range(period) => Some(period),
        };

        sqlx::query(
            "insert into gym.log_shares
               (account, id, token, mode, from_at, until_at, created_at, expires_at, is_revoked)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(account.as_str())
        .bind(share.id().as_str())
        .bind(share.token().as_str())
        .bind(share.mode().name())
        .bind(period.map(|period| period.from().millis().cast_signed()))
        .bind(period.map(|period| period.until().millis().cast_signed()))
        .bind(share.created_at().millis().cast_signed())
        .bind(share.expires_at().millis().cast_signed())
        .bind(share.is_revoked())
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        self.frozen.add(handle, account, share.id(), frozen).await
    }

    async fn revoke(
        &self,
        handle: &mut H,
        account: &AccountId,
        id: &LogShareId,
    ) -> Result<(), StoreFault> {
        sqlx::query("update gym.log_shares set is_revoked = true where account = $1 and id = $2")
            .bind(account.as_str())
            .bind(id.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        self.frozen.remove(handle, account, &[id.as_str()]).await
    }

    async fn remove_lapsed(
        &self,
        handle: &mut H,
        account: &AccountId,
        now: EpochMillis,
    ) -> Result<(), StoreFault> {
        let lapsed: Vec<String> = sqlx::query_scalar(
            "select id from gym.log_shares where account = $1 and expires_at <= $2",
        )
        .bind(account.as_str())
        .bind(now.millis().cast_signed())
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let lapsed: Vec<&str> = lapsed.iter().map(String::as_str).collect();
        self.frozen.remove(handle, account, &lapsed).await
    }

    // What the links froze refers to them, so it goes with them.
    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        sqlx::query("delete from gym.log_shares where account = $1")
            .bind(account.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
