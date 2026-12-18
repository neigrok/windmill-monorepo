use std::collections::BTreeMap;

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::clock::EpochMs;
use sync_core::digest::RowHash;
use sync_core::id::{AccountId, RequestId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{
    Batch, Dated, Request, RequestKey, RequestPart, RequestRepository, RequestState, TableWrite,
};

use crate::columns::Column;
use crate::errors::{lock_fault, store_fault};

// Server-origin calls by account and requestId, with their parts, in `sync.requests`.
pub struct PgRequests<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgRequests<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // Whether the account holds a request: one `exists` on the primary key, which leads with the account.
    pub async fn holds_owned(&mut self, account: &AccountId) -> Result<bool, StoreFault> {
        sqlx::query_scalar("select exists (select from sync.requests where account = $1)")
            .bind(account.as_str())
            .fetch_one(&mut *self.connection)
            .await
            .map_err(store_fault)
    }

    // Every request by account and requestId, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<Request>, StoreFault> {
        let rows = sqlx::query(
            "select account, request_id, encode(digest, 'hex') as digest, state::text as state,
                    result, result_hash, started_at, parts, parts_hash
             from sync.requests
             order by account, request_id",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(RequestColumns::decode).collect()
    }

    // The batch's dropped requests deleted, then its put ones written.
    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        let mut dropped = KeyColumns::new();
        let mut columns = RequestColumns::new();
        for (key, write) in batch.requests() {
            match write {
                TableWrite::Put(request) => columns.push(request),
                TableWrite::Delete => dropped.push(key),
            }
        }

        if !dropped.is_empty() {
            let delete = sqlx::query(
                "delete from sync.requests r
                 using unnest($1::text[], $2::text[]) as d(account, request_id)
                 where r.account = d.account and r.request_id = d.request_id",
            );
            dropped.bind(delete).execute(&mut *self.connection).await.map_err(store_fault)?;
        }
        if columns.is_empty() {
            return Ok(());
        }

        let upsert = sqlx::query(
            "insert into sync.requests (account, request_id, digest, state, result, result_hash,
                                        started_at, parts, parts_hash)
             select w.account, w.request_id, decode(w.digest, 'hex'),
                    w.state::sync.request_state, w.result, w.result_hash, w.started_at, w.parts,
                    w.parts_hash
             from unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::bytea[],
                         $7::bigint[], $8::text[], $9::bytea[])
                  as w(account, request_id, digest, state, result, result_hash, started_at, parts,
                       parts_hash)
             on conflict (account, request_id) do update set
               digest = excluded.digest, state = excluded.state, result = excluded.result,
               result_hash = excluded.result_hash, started_at = excluded.started_at,
               parts = excluded.parts, parts_hash = excluded.parts_hash",
        );
        columns.bind(upsert).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }
}

impl RequestRepository for PgRequests<'_> {
    async fn lock(&mut self, key: &RequestKey) -> Result<Option<Request>, StoreFault> {
        let row = sqlx::query(
            "select account, request_id, encode(digest, 'hex') as digest, state::text as state,
                    result, result_hash, started_at, parts, parts_hash
             from sync.lock_request($1, $2)",
        )
        .bind(key.account().as_str())
        .bind(key.id().as_str())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        row.as_ref().map(RequestColumns::decode).transpose()
    }

    async fn find_started_before(
        &mut self,
        after: Option<&Dated<RequestKey>>,
        before: EpochMs,
        limit: usize,
    ) -> Result<Vec<Dated<RequestKey>>, StoreFault> {
        let rows = sqlx::query(
            "select account, request_id, started_at from sync.requests
             where (started_at, account, request_id) > ($1, $2, $3) and started_at < $4
             order by started_at, account, request_id
             limit $5",
        )
        .bind(after.map_or(-1, |after| after.since().get().cast_signed()))
        .bind(after.map_or("", |after| after.key().account().as_str()))
        .bind(after.map_or("", |after| after.key().id().as_str()))
        .bind(before.get().cast_signed())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(KeyColumns::decode_dated).collect()
    }

    // Each row locked in key order, without the request's own lock: five hundred of those would take as
    // many places in the server's lock table, and its writers meet the row's lock all the same.
    async fn lock_started(
        &mut self,
        keys: &[RequestKey],
    ) -> Result<BTreeMap<RequestKey, EpochMs>, StoreFault> {
        let mut columns = KeyColumns::new();
        for key in keys {
            columns.push(key);
        }

        let lock = sqlx::query(
            "select r.account, r.request_id, r.started_at
             from unnest($1::text[], $2::text[]) as k(account, request_id)
             join sync.requests r on r.account = k.account and r.request_id = k.request_id
             order by r.account, r.request_id
             for update of r",
        );
        let rows =
            columns.bind(lock).fetch_all(&mut *self.connection).await.map_err(store_fault)?;

        let mut started = BTreeMap::new();
        for row in &rows {
            let request = KeyColumns::decode_dated(row)?;
            started.insert(request.key().clone(), request.since());
        }
        Ok(started)
    }

    async fn lock_owned(&mut self, account: &AccountId) -> Result<Vec<RequestKey>, StoreFault> {
        let rows = sqlx::query(
            "select account, request_id, started_at from sync.requests
             where account = $1
             order by account, request_id
             for update",
        )
        .bind(account.as_str())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(lock_fault)?;

        let requests = rows.iter().map(KeyColumns::decode_dated);
        requests.map(|request| Ok(request?.key().clone())).collect()
    }
}

// Requests' keys as the key columns of `sync.requests`, one array each, and read back from them.
#[derive(Default)]
pub struct KeyColumns<'r> {
    accounts: Vec<&'r str>,
    ids: Vec<&'r str>,
}

impl<'r> KeyColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, key: &'r RequestKey) {
        self.accounts.push(key.account().as_str());
        self.ids.push(key.id().as_str());
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query.bind(self.accounts).bind(self.ids)
    }

    pub fn decode(row: &PgRow) -> Result<RequestKey, StoreFault> {
        let account: String = row.try_get("account").map_err(store_fault)?;
        let id: String = row.try_get("request_id").map_err(store_fault)?;

        let account = Column::new("sync.requests.account").account(&account)?;
        let id_column = Column::new("sync.requests.request_id");
        let id = RequestId::new(&id).map_err(|error| id_column.id_error(error))?;
        Ok(RequestKey::new(account, id))
    }

    // The key beside its `started_at`.
    pub fn decode_dated(row: &PgRow) -> Result<Dated<RequestKey>, StoreFault> {
        let started_at: i64 = row.try_get("started_at").map_err(store_fault)?;
        let started_at = Column::new("sync.requests.started_at").epoch_ms(started_at)?;

        Ok(Dated::new(started_at, Self::decode(row)?))
    }
}

// Requests as `sync.requests`' columns, one array each for an `unnest`, and read back from them.
#[derive(Default)]
pub struct RequestColumns<'r> {
    keys: KeyColumns<'r>,
    digests: Vec<String>,
    states: Vec<&'static str>,
    answers: Vec<Option<String>>,
    answer_hashes: Vec<Option<[u8; 32]>>,
    started: Vec<i64>,
    parts: Vec<String>,
    part_hashes: Vec<[u8; 32]>,
}

impl<'r> RequestColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    // A result as canonical JSON text, since jsonb refuses U+0000; the parts as `[{k, result}]`; each text
    // with its hash.
    pub fn push(&mut self, request: &'r Request) {
        let written_parts = request.parts().iter().map(|part| {
            let members = BTreeMap::from([
                (Box::from("k"), Json::Number(Number::count(part.k()))),
                (Box::from("result"), part.result().clone()),
            ]);
            Json::Object(Object::new(members))
        });
        let written_parts = Canonical::new(&Json::Array(written_parts.collect()));

        self.keys.push(request.key());
        self.digests.push(request.digest().to_string());
        self.started.push(request.started_at().get().cast_signed());
        self.parts.push(written_parts.as_str().to_string());
        self.part_hashes.push(*RowHash::new(&written_parts).bytes());

        match request.state() {
            RequestState::Running => {
                self.states.push("running");
                self.answers.push(None);
                self.answer_hashes.push(None);
            }
            RequestState::Done(result) => {
                let answer = Canonical::new(result);
                self.states.push("done");
                self.answer_hashes.push(Some(*RowHash::new(&answer).bytes()));
                self.answers.push(Some(answer.as_str().to_string()));
            }
        }
    }

    // The nine arrays in the column order of `sync.requests`, from the query's first parameter.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        self.keys
            .bind(query)
            .bind(self.digests)
            .bind(self.states)
            .bind(self.answers)
            .bind(self.answer_hashes)
            .bind(self.started)
            .bind(self.parts)
            .bind(self.part_hashes)
    }

    // A request as it was stored, its answer and its parts each proven.
    pub fn decode(row: &PgRow) -> Result<Request, StoreFault> {
        let digest: String = row.try_get("digest").map_err(store_fault)?;
        let state: String = row.try_get("state").map_err(store_fault)?;
        let answer: Option<String> = row.try_get("result").map_err(store_fault)?;
        let answer_hash: Option<Vec<u8>> = row.try_get("result_hash").map_err(store_fault)?;
        let started_at: i64 = row.try_get("started_at").map_err(store_fault)?;
        let parts: String = row.try_get("parts").map_err(store_fault)?;
        let parts_hash: Vec<u8> = row.try_get("parts_hash").map_err(store_fault)?;

        let digest = Column::new("sync.requests.digest").payload_digest(&digest)?;
        let started_at = Column::new("sync.requests.started_at").epoch_ms(started_at)?;
        let mut request = Request::new(KeyColumns::decode(row)?, digest, started_at);

        let parts_column = Column::new("sync.requests.parts");
        let parts = parts_column.proven(parts.into_bytes(), &parts_hash)?;
        let Json::Array(parts) = parts_column.json(&parts)? else {
            return Err(parts_column.unexpected(parts, "a list of parts").into());
        };
        for part in parts.iter() {
            let k = part.get("k").and_then(Json::as_number).and_then(Number::safe_count);
            let Some(k) = k else {
                let found = Canonical::new(part).as_str().to_string();
                return Err(parts_column.unexpected(found, "a part's k").into());
            };
            let Some(result) = part.get("result") else {
                let found = Canonical::new(part).as_str().to_string();
                return Err(parts_column.unexpected(found, "a part's result").into());
            };
            request = request.with_part(RequestPart::new(k, result.clone()));
        }

        match (state.as_str(), answer, answer_hash) {
            ("running", None, None) => Ok(request),
            ("done", Some(answer), Some(hash)) => {
                let answer_column = Column::new("sync.requests.result");
                let answer = answer_column.proven(answer.into_bytes(), &hash)?;
                Ok(request.done(answer_column.json(&answer)?))
            }
            (state, answer, hash) => unreachable!(
                "sync.requests keeps no {state} request with {} answer and {} hash of it",
                if answer.is_some() { "an" } else { "no" },
                if hash.is_some() { "a" } else { "no" },
            ),
        }
    }
}
