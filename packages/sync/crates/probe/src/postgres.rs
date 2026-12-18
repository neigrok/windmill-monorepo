use std::collections::BTreeMap;

use sqlx::{PgConnection, Row};
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_postgres::columns::Column;
use sync_postgres::errors::store_fault;
use sync_postgres::migrate::{Migration, Migrator};
use sync_postgres::store::PgProductStorage;
use sync_server::errors::StoreFault;

use crate::tables::{Branch, Finding, ProbeTables, ProbeWrite};

pub const MIGRATOR: Migrator = Migrator::new(
    "probe",
    &[
        Migration::new(1, "probe", include_str!("../migrations/0001_probe.sql")),
        Migration::new(
            2,
            "findings",
            include_str!("../migrations/0002_findings.sql"),
        ),
    ],
);

// The probe's tables in its own schema, on the connection a write's product storage or a snapshot lends.
pub struct PgProbeTables<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgProbeTables<'t> {
    pub fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    pub async fn find_receipt(
        &mut self,
        scope: &ScopeKey,
        called: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        let resolved: Option<String> = sqlx::query_scalar(
            "select resolved from probe.receipts where scope = $1 and called = $2",
        )
        .bind(scope.as_str())
        .bind(called)
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(resolved.map(Box::from))
    }

    pub async fn find_copy(
        &mut self,
        scope: &ScopeKey,
        dst: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        let src: Option<String> =
            sqlx::query_scalar("select src from probe.copies where scope = $1 and dst = $2")
                .bind(scope.as_str())
                .bind(dst)
                .fetch_optional(&mut *self.connection)
                .await
                .map_err(store_fault)?;

        Ok(src.map(Box::from))
    }

    pub async fn find_branch(
        &mut self,
        scope: &ScopeKey,
        child: &str,
    ) -> Result<Option<Branch>, StoreFault> {
        let row =
            sqlx::query("select parent, title from probe.branches where scope = $1 and child = $2")
                .bind(scope.as_str())
                .bind(child)
                .fetch_optional(&mut *self.connection)
                .await
                .map_err(store_fault)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let parent: String = row.try_get("parent").map_err(store_fault)?;
        let title: String = row.try_get("title").map_err(store_fault)?;
        Ok(Some(Branch::new(&parent, &title)))
    }

    pub async fn find_open_run(
        &mut self,
        scope: &ScopeKey,
    ) -> Result<Option<RecordId>, StoreFault> {
        let id: Option<Vec<u8>> = sqlx::query_scalar(
            "select id from probe.findings where scope = $1 and type = 'run' order by id limit 1",
        )
        .bind(scope.as_str())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let id = id.map(|id| Column::new("probe.findings.id").record_id(&id)).transpose()?;
        Ok(id)
    }

    pub async fn find_runs_started_by(
        &mut self,
        scope: &ScopeKey,
        at: EpochMs,
    ) -> Result<Vec<RecordId>, StoreFault> {
        let ids: Vec<Vec<u8>> = sqlx::query_scalar(
            "select id from probe.findings
             where scope = $1 and type = 'run' and started_at <= $2
             order by id",
        )
        .bind(scope.as_str())
        .bind(at.get().cast_signed())
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let ids = ids.iter().map(|id| Column::new("probe.findings.id").record_id(id));
        Ok(ids.collect::<Result<_, _>>()?)
    }

    pub async fn find_by_value(
        &mut self,
        scope: &ScopeKey,
        type_name: &str,
        value: &Canonical,
    ) -> Result<Option<RecordId>, StoreFault> {
        let id: Option<Vec<u8>> = sqlx::query_scalar(
            "select id from probe.findings
             where scope = $1 and type = $2 and value = $3
             order by id limit 1",
        )
        .bind(scope.as_str())
        .bind(type_name)
        .bind(value.as_str().as_bytes())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let id = id.map(|id| Column::new("probe.findings.id").record_id(&id)).transpose()?;
        Ok(id)
    }

    // Every row as the write that puts it, book by book, each by scope and key.
    pub async fn find_all(&mut self) -> Result<Vec<ProbeWrite>, StoreFault> {
        let mut writes = Vec::new();

        let receipts = sqlx::query(
            "select scope, called, resolved from probe.receipts order by scope, called",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;
        for row in &receipts {
            let scope: String = row.try_get("scope").map_err(store_fault)?;
            let called: String = row.try_get("called").map_err(store_fault)?;
            let resolved: String = row.try_get("resolved").map_err(store_fault)?;
            writes.push(ProbeWrite::Receipt {
                scope: Column::new("probe.receipts.scope").scope_key(&scope)?,
                called: called.into(),
                resolved: resolved.into(),
            });
        }

        let copies = sqlx::query("select scope, dst, src from probe.copies order by scope, dst")
            .fetch_all(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        for row in &copies {
            let scope: String = row.try_get("scope").map_err(store_fault)?;
            let dst: String = row.try_get("dst").map_err(store_fault)?;
            let src: String = row.try_get("src").map_err(store_fault)?;
            writes.push(ProbeWrite::Copy {
                scope: Column::new("probe.copies.scope").scope_key(&scope)?,
                dst: dst.into(),
                src: src.into(),
            });
        }

        let branches = sqlx::query(
            "select scope, child, parent, title from probe.branches order by scope, child",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;
        for row in &branches {
            let scope: String = row.try_get("scope").map_err(store_fault)?;
            let child: String = row.try_get("child").map_err(store_fault)?;
            let parent: String = row.try_get("parent").map_err(store_fault)?;
            let title: String = row.try_get("title").map_err(store_fault)?;
            writes.push(ProbeWrite::Branch {
                scope: Column::new("probe.branches.scope").scope_key(&scope)?,
                child: child.into(),
                branch: Branch::new(&parent, &title),
            });
        }

        let findings = sqlx::query(
            "select scope, type, id, value, started_at from probe.findings
             order by scope, type, id",
        )
        .fetch_all(&mut *self.connection)
        .await
        .map_err(store_fault)?;
        for row in &findings {
            let scope: String = row.try_get("scope").map_err(store_fault)?;
            let type_name: String = row.try_get("type").map_err(store_fault)?;
            let id: Vec<u8> = row.try_get("id").map_err(store_fault)?;
            let value: Option<Vec<u8>> = row.try_get("value").map_err(store_fault)?;
            let started_at: Option<i64> = row.try_get("started_at").map_err(store_fault)?;

            let finding = match value {
                Some(value) => {
                    Finding::Value(Column::new("probe.findings.value").canonical(&value)?)
                }
                None => {
                    let started_at = started_at
                        .map(|at| Column::new("probe.findings.started_at").epoch_ms(at))
                        .transpose()?;
                    Finding::OpenRun { started_at }
                }
            };
            writes.push(ProbeWrite::Finding {
                scope: Column::new("probe.findings.scope").scope_key(&scope)?,
                type_name: type_name.into(),
                id: Column::new("probe.findings.id").record_id(&id)?,
                finding: Some(finding),
            });
        }

        Ok(writes)
    }

    pub async fn purge(&mut self, scopes: &[ScopeKey]) -> Result<(), StoreFault> {
        let scopes: Vec<&str> = scopes.iter().map(ScopeKey::as_str).collect();

        let deletes = [
            "delete from probe.receipts where scope = any($1::text[])",
            "delete from probe.copies where scope = any($1::text[])",
            "delete from probe.branches where scope = any($1::text[])",
            "delete from probe.findings where scope = any($1::text[])",
        ];
        for delete in deletes {
            sqlx::query(delete)
                .bind(&scopes)
                .persistent(false)
                .execute(&mut *self.connection)
                .await
                .map_err(store_fault)?;
        }

        Ok(())
    }

    // Every key that names the account lies from `acct:<id>/` up to `acct:<id>0`, `0` being the byte after
    // `/`, which no account id holds: one range of each table's key.
    pub async fn forget(&mut self, account: &AccountId) -> Result<(), StoreFault> {
        let first = format!("acct:{}/", account.as_str());
        let past = format!("acct:{}0", account.as_str());

        let deletes = [
            "delete from probe.receipts where scope >= $1 and scope < $2",
            "delete from probe.copies where scope >= $1 and scope < $2",
            "delete from probe.branches where scope >= $1 and scope < $2",
            "delete from probe.findings where scope >= $1 and scope < $2",
        ];
        for delete in deletes {
            sqlx::query(delete)
                .bind(&first)
                .bind(&past)
                .execute(&mut *self.connection)
                .await
                .map_err(store_fault)?;
        }

        Ok(())
    }

    // One upsert per book the writes touch, and one delete of the findings they end; of two writes
    // to one key the later stands.
    pub async fn write(&mut self, writes: &[ProbeWrite]) -> Result<(), StoreFault> {
        let mut receipts: BTreeMap<&ScopeKey, BTreeMap<&str, &str>> = BTreeMap::new();
        let mut copies: BTreeMap<&ScopeKey, BTreeMap<&str, &str>> = BTreeMap::new();
        let mut branches: BTreeMap<&ScopeKey, BTreeMap<&str, &Branch>> = BTreeMap::new();
        let mut findings: BTreeMap<(&ScopeKey, &str, &RecordId), Option<&Finding>> =
            BTreeMap::new();
        for write in writes {
            match write {
                ProbeWrite::Receipt {
                    scope,
                    called,
                    resolved,
                } => {
                    receipts.entry(scope).or_default().insert(called, resolved);
                }
                ProbeWrite::Copy { scope, dst, src } => {
                    copies.entry(scope).or_default().insert(dst, src);
                }
                ProbeWrite::Branch {
                    scope,
                    child,
                    branch,
                } => {
                    branches.entry(scope).or_default().insert(child, branch);
                }
                ProbeWrite::Finding {
                    scope,
                    type_name,
                    id,
                    finding,
                } => {
                    findings.insert((scope, type_name, id), finding.as_ref());
                }
            }
        }

        if !receipts.is_empty() {
            let mut scopes = Vec::new();
            let mut called = Vec::new();
            let mut resolved = Vec::new();
            for (scope, book) in &receipts {
                for (called_name, resolved_name) in book {
                    scopes.push(scope.as_str());
                    called.push(*called_name);
                    resolved.push(*resolved_name);
                }
            }

            sqlx::query(
                "insert into probe.receipts (scope, called, resolved)
                 select * from unnest($1::text[], $2::text[], $3::text[])
                 on conflict (scope, called) do update set resolved = excluded.resolved",
            )
            .bind(scopes)
            .bind(called)
            .bind(resolved)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }

        if !copies.is_empty() {
            let mut scopes = Vec::new();
            let mut dsts = Vec::new();
            let mut srcs = Vec::new();
            for (scope, book) in &copies {
                for (dst, src) in book {
                    scopes.push(scope.as_str());
                    dsts.push(*dst);
                    srcs.push(*src);
                }
            }

            sqlx::query(
                "insert into probe.copies (scope, dst, src)
                 select * from unnest($1::text[], $2::text[], $3::text[])
                 on conflict (scope, dst) do update set src = excluded.src",
            )
            .bind(scopes)
            .bind(dsts)
            .bind(srcs)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }

        if !branches.is_empty() {
            let mut scopes = Vec::new();
            let mut children = Vec::new();
            let mut parents = Vec::new();
            let mut titles = Vec::new();
            for (scope, book) in &branches {
                for (child, branch) in book {
                    scopes.push(scope.as_str());
                    children.push(*child);
                    parents.push(branch.parent());
                    titles.push(branch.title());
                }
            }

            sqlx::query(
                "insert into probe.branches (scope, child, parent, title)
                 select * from unnest($1::text[], $2::text[], $3::text[], $4::text[])
                 on conflict (scope, child) do update set
                   parent = excluded.parent, title = excluded.title",
            )
            .bind(scopes)
            .bind(children)
            .bind(parents)
            .bind(titles)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }

        let mut scopes = Vec::new();
        let mut types = Vec::new();
        let mut ids = Vec::new();
        let mut values = Vec::new();
        let mut started = Vec::new();
        let mut lost_scopes = Vec::new();
        let mut lost_types = Vec::new();
        let mut lost_ids = Vec::new();
        for ((scope, type_name, id), finding) in findings {
            let id = id.canonical().as_str().as_bytes();
            let Some(finding) = finding else {
                lost_scopes.push(scope.as_str());
                lost_types.push(type_name);
                lost_ids.push(id);
                continue;
            };

            let (value, started_at) = match finding {
                Finding::Value(value) => (Some(value.as_str().as_bytes()), None),
                Finding::OpenRun { started_at } => (None, *started_at),
            };
            scopes.push(scope.as_str());
            types.push(type_name);
            ids.push(id);
            values.push(value);
            started.push(started_at.map(|at| at.get().cast_signed()));
        }

        if !ids.is_empty() {
            sqlx::query(
                "insert into probe.findings (scope, type, id, value, started_at)
                 select * from unnest($1::text[], $2::text[], $3::bytea[], $4::bytea[], $5::bigint[])
                 on conflict (scope, type, id) do update set
                   value = excluded.value, started_at = excluded.started_at",
            )
            .bind(scopes)
            .bind(types)
            .bind(ids)
            .bind(values)
            .bind(started)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }

        if !lost_ids.is_empty() {
            sqlx::query(
                "delete from probe.findings f
                 using unnest($1::text[], $2::text[], $3::bytea[]) as l(scope, type, id)
                 where f.scope = l.scope and f.type = l.type and f.id = l.id",
            )
            .bind(lost_scopes)
            .bind(lost_types)
            .bind(lost_ids)
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;
        }

        Ok(())
    }
}

// A PostgreSQL write's product storage runs the probe's SQL in the admitting transaction, committed with it.
impl ProbeTables for PgProductStorage {
    async fn find_receipt(
        &mut self,
        scope: &ScopeKey,
        called: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        PgProbeTables::new(self.connection()).find_receipt(scope, called).await
    }

    async fn find_copy(
        &mut self,
        scope: &ScopeKey,
        dst: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        PgProbeTables::new(self.connection()).find_copy(scope, dst).await
    }

    async fn find_branch(
        &mut self,
        scope: &ScopeKey,
        child: &str,
    ) -> Result<Option<Branch>, StoreFault> {
        PgProbeTables::new(self.connection()).find_branch(scope, child).await
    }

    async fn find_open_run(&mut self, scope: &ScopeKey) -> Result<Option<RecordId>, StoreFault> {
        PgProbeTables::new(self.connection()).find_open_run(scope).await
    }

    async fn find_runs_started_by(
        &mut self,
        scope: &ScopeKey,
        at: EpochMs,
    ) -> Result<Vec<RecordId>, StoreFault> {
        PgProbeTables::new(self.connection()).find_runs_started_by(scope, at).await
    }

    async fn find_by_value(
        &mut self,
        scope: &ScopeKey,
        type_name: &str,
        value: &Canonical,
    ) -> Result<Option<RecordId>, StoreFault> {
        PgProbeTables::new(self.connection()).find_by_value(scope, type_name, value).await
    }

    async fn write(&mut self, writes: &[ProbeWrite]) -> Result<(), StoreFault> {
        PgProbeTables::new(self.connection()).write(writes).await
    }

    async fn purge(&mut self, scopes: &[ScopeKey]) -> Result<(), StoreFault> {
        PgProbeTables::new(self.connection()).purge(scopes).await
    }

    async fn forget(&mut self, account: &AccountId) -> Result<(), StoreFault> {
        PgProbeTables::new(self.connection()).forget(account).await
    }
}
