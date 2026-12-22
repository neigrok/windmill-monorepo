use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::digest::AccountMark;
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Account, AccountRepository, Batch, TableWrite};

use crate::columns::Column;
use crate::errors::{lock_fault, store_fault};

// What the engine keeps of the platform's accounts: each owner's display name, in `sync.accounts`.
pub struct PgAccounts<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgAccounts<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // Every account in id order, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<Account>, StoreFault> {
        let rows = sqlx::query("select id, name, name_order from sync.accounts order by id")
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        rows.iter().map(AccountColumns::decode).collect()
    }

    // The accounts upserted, as the platform's sign-up and rename put them.
    pub async fn put(&mut self, accounts: &[Account]) -> Result<(), StoreFault> {
        if accounts.is_empty() {
            return Ok(());
        }

        let mut columns = AccountColumns::new();
        for account in accounts {
            columns.push(account);
        }

        let upsert = sqlx::query(
            "insert into sync.accounts (id, name, name_order)
             select w.id, w.name, w.name_order
             from unnest($1::text[], $2::text[], $3::bigint[]) as w(id, name, name_order)
             on conflict (id) do update set name = excluded.name, name_order = excluded.name_order",
        );
        columns.bind(upsert).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }

    // The batch's names put, then the rows of the accounts it deletes gone.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        let mut named = Vec::new();
        let mut deleted = Vec::new();
        for (id, write) in batch.accounts() {
            match write {
                TableWrite::Put(account) => named.push(account.clone()),
                TableWrite::Delete => deleted.push(id.as_str()),
            }
        }
        self.put(&named).await?;
        if deleted.is_empty() {
            return Ok(());
        }

        sqlx::query("delete from sync.accounts where id = any($1::text[])")
            .bind(deleted)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl AccountRepository for PgAccounts<'_> {
    // A transaction's lock, as each write takes from its BEGIN, so it ends with the erasure it guards.
    async fn lock(&mut self, account: &AccountId) -> Result<(), StoreFault> {
        let mark = AccountMark::new(account);

        sqlx::query("select pg_advisory_xact_lock($1)")
            .bind(mark.lock_key())
            .execute(&mut *self.connection)
            .await
            .map_err(lock_fault)?;

        Ok(())
    }

    async fn find(&mut self, ids: &[AccountId]) -> Result<Vec<Account>, StoreFault> {
        let ids: Vec<&str> = ids.iter().map(AccountId::as_str).collect();

        let rows = sqlx::query(
            "select id, name, name_order from sync.accounts where id = any($1::text[]) order by id",
        )
        .bind(ids)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(AccountColumns::decode).collect()
    }
}

// Accounts as `sync.accounts`' columns, one array each for an `unnest`, and read back from them.
#[derive(Default)]
pub struct AccountColumns<'a> {
    ids: Vec<&'a str>,
    names: Vec<&'a str>,
    name_orders: Vec<i64>,
}

impl<'a> AccountColumns<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, account: &'a Account) {
        self.ids.push(account.id().as_str());
        self.names.push(account.name());
        self.name_orders.push(account.name_order().get().cast_signed());
    }

    // The three arrays in the column order of `sync.accounts`, from the query's first parameter.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query.bind(self.ids).bind(self.names).bind(self.name_orders)
    }

    pub fn decode(row: &PgRow) -> Result<Account, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let name: String = row.try_get("name").map_err(store_fault)?;
        let name_order: i64 = row.try_get("name_order").map_err(store_fault)?;

        let id = Column::new("sync.accounts.id").account(&id)?;
        let name = Column::new("sync.accounts.name").account_name(&name)?;
        let name_order = Column::new("sync.accounts.name_order").name_order(name_order)?;
        Ok(Account::new(id, name, name_order))
    }
}
