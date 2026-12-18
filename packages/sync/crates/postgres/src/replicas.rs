use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch, Bound, Dated, Replica, ReplicaRepository, TableWrite};

use crate::columns::Column;
use crate::errors::{lock_fault, store_fault};

// The replicas bound to their accounts, with the last intent number each admitted and when it was seen.
pub struct PgReplicas<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgReplicas<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // Whether the account holds a replica: one `exists` on `replicas_owned`.
    pub async fn holds_owned(&mut self, account: &AccountId) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select exists (select from sync.replicas where account = $1)")
            .bind(account.as_str())
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // Every replica in id order, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<Replica>, StoreFault> {
        let rows =
            sqlx::query("select id, account, last_n, last_seen from sync.replicas order by id")
                .fetch_all(&mut *self.connection)
                .await
                .map_err(store_fault)?;

        rows.iter().map(ReplicaColumns::decode).collect()
    }

    // The batch's dropped replicas deleted and its put ones written, in one statement.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.replicas().is_empty() {
            return Ok(());
        }

        let mut columns = ReplicaColumns::new();
        for (id, write) in batch.replicas() {
            columns.push(id, write);
        }

        let write = sqlx::query(
            "with written as (
               select * from unnest($1::text[], $2::text[], $3::bigint[], $4::bigint[])
                 as w(id, account, last_n, last_seen)
             ),
             dropped as (
               delete from sync.replicas r using written w where w.account is null and r.id = w.id
             )
             insert into sync.replicas (id, account, last_n, last_seen)
             select w.id, w.account, w.last_n, w.last_seen from written w where w.account is not null
             on conflict (id) do update set
               account = excluded.account, last_n = excluded.last_n, last_seen = excluded.last_seen",
        );
        columns.bind(write).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }
}

impl ReplicaRepository for PgReplicas<'_> {
    async fn bind(
        &mut self,
        replica: &ReplicaId,
        account: &AccountId,
        now: EpochMs,
    ) -> Result<Bound, StoreFault> {
        let row = sqlx::query(
            "select id, account, last_n, last_seen, inserted from sync.bind_replica($1, $2, $3, $4)",
        )
        .bind(replica.as_str())
        .bind(account.as_str())
        .bind(now.get().cast_signed())
        .bind(Replica::stale_through(now).map_or(-1, |stale| stale.get().cast_signed()))
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let inserted: bool = row.try_get("inserted").map_err(store_fault)?;
        Ok(Bound::new(ReplicaColumns::decode(&row)?, inserted))
    }

    async fn lock(&mut self, replica: &ReplicaId) -> Result<Option<Replica>, StoreFault> {
        let row = sqlx::query(
            "select id, account, last_n, last_seen from sync.replicas where id = $1 for update",
        )
        .bind(replica.as_str())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        row.as_ref().map(ReplicaColumns::decode).transpose()
    }

    async fn find_seen_before(
        &mut self,
        after: Option<&Dated<ReplicaId>>,
        before: EpochMs,
        limit: usize,
    ) -> Result<Vec<Dated<ReplicaId>>, StoreFault> {
        let rows = sqlx::query(
            "select id, last_seen from sync.replicas
             where (last_seen, id) > ($1, $2) and last_seen < $3
             order by last_seen, id
             limit $4",
        )
        .bind(after.map_or(-1, |after| after.since().get().cast_signed()))
        .bind(after.map_or("", |after| after.key().as_str()))
        .bind(before.get().cast_signed())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let mut found = Vec::new();
        for row in &rows {
            let last_seen: i64 = row.try_get("last_seen").map_err(store_fault)?;
            let id: String = row.try_get("id").map_err(store_fault)?;

            let last_seen = Column::new("sync.replicas.last_seen").epoch_ms(last_seen)?;
            let id = Column::new("sync.replicas.id").replica(&id)?;
            found.push(Dated::new(last_seen, id));
        }
        Ok(found)
    }

    // Each locked in id order, read as its last writer left it.
    async fn lock_all(&mut self, replicas: &[ReplicaId]) -> Result<Vec<Replica>, StoreFault> {
        let ids: Vec<&str> = replicas.iter().map(ReplicaId::as_str).collect();

        let rows = sqlx::query(
            "select id, account, last_n, last_seen from sync.replicas
             where id = any($1::text[])
             order by id
             for update",
        )
        .bind(ids)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(ReplicaColumns::decode).collect()
    }

    async fn lock_owned(&mut self, account: &AccountId) -> Result<Vec<ReplicaId>, StoreFault> {
        let ids: Vec<String> = sqlx::query_scalar(
            "select id from sync.replicas
             where account = $1
             order by id
             for update",
        )
        .bind(account.as_str())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(lock_fault)?;

        let ids = ids.iter().map(|id| Column::new("sync.replicas.id").replica(id));
        Ok(ids.collect::<Result<_, _>>()?)
    }
}

// Replica writes as `sync.replicas`' columns, and read back; a dropped one holds no account.
#[derive(Default)]
pub struct ReplicaColumns<'r> {
    ids: Vec<&'r str>,
    accounts: Vec<Option<&'r str>>,
    last_ns: Vec<Option<i64>>,
    last_seens: Vec<Option<i64>>,
}

impl<'r> ReplicaColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, id: &'r ReplicaId, write: &'r TableWrite<Replica>) {
        self.ids.push(id.as_str());

        match write {
            TableWrite::Put(replica) => {
                self.accounts.push(Some(replica.account().as_str()));
                self.last_ns.push(Some(replica.last_n().get().cast_signed()));
                self.last_seens.push(Some(replica.last_seen().get().cast_signed()));
            }
            TableWrite::Delete => {
                self.accounts.push(None);
                self.last_ns.push(None);
                self.last_seens.push(None);
            }
        }
    }

    // The four arrays in the column order of `sync.replicas`, from the query's first parameter.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query.bind(self.ids).bind(self.accounts).bind(self.last_ns).bind(self.last_seens)
    }

    pub fn decode(row: &PgRow) -> Result<Replica, StoreFault> {
        let id: String = row.try_get("id").map_err(store_fault)?;
        let account: String = row.try_get("account").map_err(store_fault)?;
        let last_n: i64 = row.try_get("last_n").map_err(store_fault)?;
        let last_seen: i64 = row.try_get("last_seen").map_err(store_fault)?;

        let id = Column::new("sync.replicas.id").replica(&id)?;
        let account = Column::new("sync.replicas.account").account(&account)?;
        let last_n = Column::new("sync.replicas.last_n").intent_number(last_n)?;
        let last_seen = Column::new("sync.replicas.last_seen").epoch_ms(last_seen)?;
        Ok(Replica::new(id, account, last_seen).with_last_n(last_n))
    }
}
