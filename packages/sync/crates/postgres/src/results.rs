use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::digest::RowHash;
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch, ResultKey, ResultRepository, ResultWrite, StoredResult};

use crate::columns::Column;
use crate::errors::store_fault;

// Each replica intent's answer and fault count, in `sync.results`.
pub struct PgResults<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgResults<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // Every result by replica and intent number, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<StoredResult>, StoreFault> {
        let rows = sqlx::query(
            "select replica, n, encode(digest, 'hex') as digest, result, result_hash, faults
             from sync.results
             order by replica, n",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(ResultColumns::decode).collect()
    }

    // Each replica's results pruned through its mark, then those written. The prune spares those by its own
    // condition, as PostgreSQL leaves open what comes of a row that two parts of one statement change. It looks
    // each replica up by itself (`offset 0` keeps the planner from joining them) and deletes by place: as a
    // join it reads the whole table wherever the server has no statistics of it, as after a restore.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.results().is_empty() {
            return Ok(());
        }

        let mut columns = ResultColumns::new();
        for (replica, write) in batch.results() {
            columns.push(replica, write);
        }

        let write = sqlx::query(
            "with pruned as (
               delete from sync.results
               where ctid = any(array(
                 select f.place
                 from unnest($1::text[], $2::bigint[]) as p(replica, through)
                 cross join lateral (
                   select r.ctid as place, r.replica, r.n from sync.results r
                   where r.replica = p.replica and r.n <= p.through
                   offset 0
                 ) f
                 where (f.replica, f.n) not in (
                   select w.replica, w.n from unnest($3::text[], $4::bigint[]) as w(replica, n)
                 )
               ))
             )
             insert into sync.results (replica, n, digest, result, result_hash, faults)
             select w.replica, w.n, decode(w.digest, 'hex'), w.result, w.result_hash, w.faults
             from unnest($3::text[], $4::bigint[], $5::text[], $6::text[], $7::bytea[], $8::bigint[])
                  as w(replica, n, digest, result, result_hash, faults)
             on conflict (replica, n) do update set
               digest = excluded.digest, result = excluded.result,
               result_hash = excluded.result_hash, faults = excluded.faults",
        );
        columns.bind(write).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }

    // Every result these replicas have, each replica looked up by itself as the prune does.
    pub async fn count(&mut self, replicas: &[&ReplicaId]) -> Result<u64, StoreFault> {
        let replicas: Vec<&str> = replicas.iter().map(|replica| replica.as_str()).collect();

        let counted: i64 = sqlx::query_scalar(
            "select count(*)
             from unnest($1::text[]) as k(replica)
             cross join lateral (
               select from sync.results r where r.replica = k.replica
               offset 0
             ) f",
        )
        .bind(replicas)
        .persistent(false)
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(Column::new("count(sync.results)").count(counted)?)
    }
}

impl ResultRepository for PgResults<'_> {
    async fn find(&mut self, keys: &[ResultKey]) -> Result<Vec<StoredResult>, StoreFault> {
        let replicas: Vec<&str> = keys.iter().map(|key| key.replica().as_str()).collect();
        let ns: Vec<i64> = keys.iter().map(|key| key.n().get().cast_signed()).collect();

        let rows = sqlx::query(
            "select r.replica, r.n, encode(r.digest, 'hex') as digest, r.result,
                    r.result_hash, r.faults
             from sync.results r
             where (r.replica, r.n) in (select * from unnest($1::text[], $2::bigint[]))
             order by r.replica, r.n",
        )
        .bind(replicas)
        .bind(ns)
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(ResultColumns::decode).collect()
    }
}

// Result writes as `sync.results`' columns, each replica's prune mark first, and read back.
#[derive(Default)]
pub struct ResultColumns<'r> {
    pruned_replicas: Vec<&'r str>,
    pruned_through: Vec<i64>,
    replicas: Vec<&'r str>,
    ns: Vec<i64>,
    digests: Vec<String>,
    answers: Vec<Option<String>>,
    answer_hashes: Vec<Option<[u8; 32]>>,
    faults: Vec<i64>,
}

impl<'r> ResultColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    // An answer as canonical JSON text, since jsonb refuses U+0000, with its hash; none while it faults.
    pub fn push(&mut self, replica: &'r ReplicaId, write: &'r ResultWrite) {
        if let Some(through) = write.pruned_through() {
            self.pruned_replicas.push(replica.as_str());
            self.pruned_through.push(through.get().cast_signed());
        }

        for result in write.results().values() {
            let answer = result.result().map(Canonical::new);
            self.replicas.push(replica.as_str());
            self.ns.push(result.key().n().get().cast_signed());
            self.digests.push(result.digest().to_string());
            self.answer_hashes.push(answer.as_ref().map(|answer| *RowHash::new(answer).bytes()));
            self.answers.push(answer.map(|answer| answer.as_str().to_string()));
            self.faults.push(result.faults().cast_signed());
        }
    }

    // The prune's two arrays, then the six in the column order of `sync.results`.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.pruned_replicas)
            .bind(self.pruned_through)
            .bind(self.replicas)
            .bind(self.ns)
            .bind(self.digests)
            .bind(self.answers)
            .bind(self.answer_hashes)
            .bind(self.faults)
    }

    // A result as it was stored, its answer proven.
    pub fn decode(row: &PgRow) -> Result<StoredResult, StoreFault> {
        let replica: String = row.try_get("replica").map_err(store_fault)?;
        let n: i64 = row.try_get("n").map_err(store_fault)?;
        let digest: String = row.try_get("digest").map_err(store_fault)?;
        let answer: Option<String> = row.try_get("result").map_err(store_fault)?;
        let answer_hash: Option<Vec<u8>> = row.try_get("result_hash").map_err(store_fault)?;
        let faults: i64 = row.try_get("faults").map_err(store_fault)?;

        let replica = Column::new("sync.results.replica").replica(&replica)?;
        let n = Column::new("sync.results.n").intent_number(n)?;
        let digest = Column::new("sync.results.digest").payload_digest(&digest)?;
        let answer_column = Column::new("sync.results.result");
        let answer = match (answer, answer_hash) {
            (Some(answer), Some(hash)) => {
                let answer = answer_column.proven(answer.into_bytes(), &hash)?;
                Some(answer_column.json(&answer)?)
            }
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                unreachable!("sync.results keeps an answer and its hash together")
            }
        };
        let faults = Column::new("sync.results.faults").count(faults)?;

        let key = ResultKey::new(replica, n);
        Ok(StoredResult::new(key, digest, answer, faults))
    }
}
