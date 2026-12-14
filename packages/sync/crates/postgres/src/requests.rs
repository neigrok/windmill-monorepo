use std::collections::BTreeMap;

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, Postgres, Row};
use sync_core::id::RequestId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{
    Batch, Request, RequestKey, RequestPart, RequestRepository, RequestState,
};

use crate::columns::Column;
use crate::errors::store_fault;

// Server-origin calls by account and requestId, with their parts, in `sync.requests`.
pub struct PgRequests<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgRequests<'t> {
    pub fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // Every request by account and requestId, as a server state writes them.
    pub async fn find_all(&mut self) -> Result<Vec<Request>, StoreFault> {
        let rows = sqlx::query(
            "select account, request_id, encode(digest, 'hex') as digest, state::text as state,
                    result, started_at, parts
             from sync.requests
             order by account, request_id",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(RequestColumns::decode).collect()
    }

    pub async fn write(&mut self, batch: &Batch) -> Result<(), StoreFault> {
        if batch.requests().is_empty() {
            return Ok(());
        }

        let mut columns = RequestColumns::new();
        for request in batch.requests().values() {
            columns.push(request);
        }

        let upsert = sqlx::query(
            "insert into sync.requests (account, request_id, digest, state, result, started_at,
                                        parts)
             select w.account, w.request_id, decode(w.digest, 'hex'),
                    w.state::sync.request_state, w.result, w.started_at, w.parts
             from unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[],
                         $6::bigint[], $7::text[])
                  as w(account, request_id, digest, state, result, started_at, parts)
             on conflict (account, request_id) do update set
               digest = excluded.digest, state = excluded.state, result = excluded.result,
               started_at = excluded.started_at, parts = excluded.parts",
        );
        columns.bind(upsert).execute(&mut *self.connection).await.map_err(store_fault)?;

        Ok(())
    }
}

impl RequestRepository for PgRequests<'_> {
    async fn lock(&mut self, key: &RequestKey) -> Result<Option<Request>, StoreFault> {
        let row = sqlx::query(
            "select account, request_id, encode(digest, 'hex') as digest, state::text as state,
                    result, started_at, parts
             from sync.lock_request($1, $2)",
        )
        .bind(key.account().as_str())
        .bind(key.id().as_str())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        row.as_ref().map(RequestColumns::decode).transpose()
    }
}

// Requests as `sync.requests`' columns, one array each for an `unnest`, and read back from them.
#[derive(Default)]
pub struct RequestColumns<'r> {
    accounts: Vec<&'r str>,
    ids: Vec<&'r str>,
    digests: Vec<String>,
    states: Vec<&'static str>,
    answers: Vec<Option<String>>,
    started: Vec<i64>,
    parts: Vec<String>,
}

impl<'r> RequestColumns<'r> {
    pub fn new() -> Self {
        Self::default()
    }

    // A result as canonical JSON text, since jsonb refuses U+0000; the parts as `[{k, result}]`.
    pub fn push(&mut self, request: &'r Request) {
        let written_parts = request.parts().iter().map(|part| {
            let members = BTreeMap::from([
                (Box::from("k"), Json::Number(Number::count(part.k()))),
                (Box::from("result"), part.result().clone()),
            ]);
            Json::Object(Object::new(members))
        });
        let written_parts = Canonical::new(&Json::Array(written_parts.collect()));

        self.accounts.push(request.key().account().as_str());
        self.ids.push(request.key().id().as_str());
        self.digests.push(request.digest().to_string());
        self.started.push(request.started_at().get().cast_signed());
        self.parts.push(written_parts.as_str().to_string());

        match request.state() {
            RequestState::Running => {
                self.states.push("running");
                self.answers.push(None);
            }
            RequestState::Done(result) => {
                self.states.push("done");
                self.answers.push(Some(Canonical::new(result).as_str().to_string()));
            }
        }
    }

    // The seven arrays in the column order of `sync.requests`, from the query's first parameter.
    pub fn bind<'q>(
        self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.accounts)
            .bind(self.ids)
            .bind(self.digests)
            .bind(self.states)
            .bind(self.answers)
            .bind(self.started)
            .bind(self.parts)
    }

    pub fn decode(row: &PgRow) -> Result<Request, StoreFault> {
        let account: String = row.try_get("account").map_err(store_fault)?;
        let id: String = row.try_get("request_id").map_err(store_fault)?;
        let digest: String = row.try_get("digest").map_err(store_fault)?;
        let state: String = row.try_get("state").map_err(store_fault)?;
        let answer: Option<String> = row.try_get("result").map_err(store_fault)?;
        let started_at: i64 = row.try_get("started_at").map_err(store_fault)?;
        let parts: String = row.try_get("parts").map_err(store_fault)?;

        let account = Column::new("sync.requests.account").account(&account)?;
        let id_column = Column::new("sync.requests.request_id");
        let id = RequestId::new(&id).map_err(|error| id_column.id_error(error))?;
        let digest = Column::new("sync.requests.digest").payload_digest(&digest)?;
        let started_at = Column::new("sync.requests.started_at").epoch_ms(started_at)?;
        let mut request = Request::new(RequestKey::new(account, id), digest, started_at);

        let parts_column = Column::new("sync.requests.parts");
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

        match (state.as_str(), answer) {
            ("running", None) => Ok(request),
            ("done", Some(answer)) => {
                let answer = Column::new("sync.requests.result").json(&answer)?;
                Ok(request.done(answer))
            }
            (state, answer) => {
                unreachable!("sync.requests keeps no {state} request with result {answer:?}")
            }
        }
    }
}
