use binding::binding::JournalBinding;
use echoes::echo_account::{BacklogCuts, EchoAccount, EchoesAnswer};
use echoes::errors::{BatchError, OptimisticLockingError};
use echoes::ids::{AccountId, Version};
use echoes::ports::EchoAccountRepository;
use echoes::work::RecentJudgements;
use product_journal::clock::EpochMillis;
use product_journal::day::Month;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::echo_tables::PgEchoTables;

// `journal.echo_accounts`, keyed by the account.

impl<H: PgHandle> EchoAccountRepository<H> for PgEchoTables {
    type Fault = StoreFault;

    async fn find_account(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<Option<EchoAccount>, StoreFault> {
        let found: Option<EchoAccountRow> =
            sqlx::query_as("select * from journal.echo_accounts where account = $1")
                .bind(account.as_str())
                .fetch_optional(handle.connection())
                .await
                .map_err(store_fault)?;

        Ok(found.map(EchoAccountRow::account).transpose()?)
    }

    async fn find_waiting(
        &self,
        handle: &mut H,
        now: EpochMillis,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<EchoAccount>, StoreFault> {
        let found: Vec<EchoAccountRow> = sqlx::query_as(
            "select * from journal.echo_accounts waiting
             where is_on and held_until <= $1
               and exists (
                 select from journal.echo_pages page
                 where page.account = waiting.account and page.ready_at <= $1)
             order by served_at, account
             offset $2 limit $3",
        )
        .bind(now.millis().cast_signed())
        .bind(offset as i64)
        .bind(limit as i64)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        let accounts = found.into_iter().map(EchoAccountRow::account);
        Ok(accounts.collect::<Result<_, UnreadColumn>>()?)
    }

    async fn find_paid_at(&self, handle: &mut H) -> Result<EpochMillis, StoreFault> {
        let paid_at: i64 =
            sqlx::query_scalar("select coalesce(max(paid_at), 0) from journal.echo_accounts")
                .fetch_one(handle.connection())
                .await
                .map_err(store_fault)?;

        Ok(EpochMillis::new(paid_at.cast_unsigned()))
    }
}

impl PgEchoTables {
    // At a new version, or refused where the row is no more the one that was loaded: moved, erased, or made since.
    pub async fn save_account<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &EchoAccount,
    ) -> Result<(), BatchError<StoreFault>> {
        let row = EchoAccountRow::new(account);

        let saved = sqlx::query(
            "insert into journal.echo_accounts (
               account, is_on, answered_at, held_until, served_at, paid_at, judged_at, cuts_month, cuts, version)
             select $1, $2, $3, $4, $5, $6, $7, $8, $9, 1
             where $10 = 0 or exists (select from journal.echo_accounts where account = $1)
             on conflict (account) do update set
               is_on = excluded.is_on, answered_at = excluded.answered_at, held_until = excluded.held_until,
               served_at = excluded.served_at, paid_at = excluded.paid_at, judged_at = excluded.judged_at,
               cuts_month = excluded.cuts_month, cuts = excluded.cuts, version = echo_accounts.version + 1
             where echo_accounts.version = $10",
        )
        .bind(row.account)
        .bind(row.is_on)
        .bind(row.answered_at)
        .bind(row.held_until)
        .bind(row.served_at)
        .bind(row.paid_at)
        .bind(row.judged_at)
        .bind(row.cuts_month)
        .bind(row.cuts)
        .bind(row.version)
        .execute(handle.connection())
        .await
        .map_err(|error| BatchError::Fault(store_fault(error)))?;

        if saved.rows_affected() == 0 {
            return Err(BatchError::Conflict(OptimisticLockingError::Account {
                account: account.account().clone(),
                loaded: account.version(),
            }));
        }
        Ok(())
    }

    pub async fn erase_account<H: PgHandle>(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> Result<(), StoreFault> {
        sqlx::query("delete from journal.echo_accounts where account = $1")
            .bind(account.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

// An echo account in its columns.
pub struct EchoAccountRow {
    account: String,
    is_on: Option<bool>,
    answered_at: Option<i64>,
    held_until: i64,
    served_at: i64,
    paid_at: i64,
    judged_at: Vec<i64>,
    cuts_month: i64,
    cuts: i32,
    version: i64,
}

impl EchoAccountRow {
    pub fn new(account: &EchoAccount) -> EchoAccountRow {
        let answer = account.answer();
        let judged_at = account.judged().times().iter().map(|time| time.millis().cast_signed());

        EchoAccountRow {
            account: account.account().as_str().to_owned(),
            is_on: answer.map(|answer| answer.is_on()),
            answered_at: answer.map(|answer| answer.answered_at().millis().cast_signed()),
            held_until: account.held_until().millis().cast_signed(),
            served_at: account.served_at().millis().cast_signed(),
            paid_at: account.paid_at().millis().cast_signed(),
            judged_at: judged_at.collect(),
            cuts_month: account.cuts().month().number().cast_signed(),
            cuts: account.cuts().count().cast_signed(),
            version: account.version().value().cast_signed(),
        }
    }

    pub fn account(self) -> Result<EchoAccount, UnreadColumn> {
        let time = |millis: i64| EpochMillis::new(millis.cast_unsigned());

        let answer = match (self.is_on, self.answered_at) {
            (Some(is_on), Some(answered_at)) => Some(EchoesAnswer::new(is_on, time(answered_at))),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                let column = "journal.echo_accounts.answered_at";
                return Err(UnreadColumn::new(JournalBinding::PRODUCT, column, &[]));
            }
        };

        let account = EchoAccount::held(
            AccountId::new(&self.account),
            answer,
            time(self.held_until),
            time(self.served_at),
            RecentJudgements::new(self.judged_at.into_iter().map(time).collect()),
            BacklogCuts::new(
                Month::new(self.cuts_month.cast_unsigned()),
                self.cuts.cast_unsigned(),
            ),
            Version::new(self.version.cast_unsigned()),
        );

        Ok(account.with_paid_answer(time(self.paid_at)))
    }
}

impl FromRow<'_, PgRow> for EchoAccountRow {
    fn from_row(row: &PgRow) -> Result<EchoAccountRow, sqlx::Error> {
        Ok(EchoAccountRow {
            account: row.try_get("account")?,
            is_on: row.try_get("is_on")?,
            answered_at: row.try_get("answered_at")?,
            held_until: row.try_get("held_until")?,
            served_at: row.try_get("served_at")?,
            paid_at: row.try_get("paid_at")?,
            judged_at: row.try_get("judged_at")?,
            cuts_month: row.try_get("cuts_month")?,
            cuts: row.try_get("cuts")?,
            version: row.try_get("version")?,
        })
    }
}
