use std::collections::BTreeMap;

use sqlx::{PgConnection, Row};
use sync_core::id::ScopeKey;
use sync_postgres::columns::Column;
use sync_postgres::errors::store_fault;
use sync_postgres::migrate::{Migration, Migrator};
use sync_postgres::store::PgWrite;
use sync_server::errors::StoreFault;

use crate::tables::{Branch, ProbeTables, ProbeWrite};

pub const MIGRATOR: Migrator = Migrator::new(
    "probe",
    &[Migration::new(
        1,
        "probe",
        include_str!("../migrations/0001_probe.sql"),
    )],
);

// The probe's tables in its own schema, on the connection of the engine's transaction.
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

        Ok(writes)
    }

    // One upsert per book the writes touch; of two writes to one key the later stands.
    pub async fn write(&mut self, writes: &[ProbeWrite]) -> Result<(), StoreFault> {
        let mut receipts: BTreeMap<&ScopeKey, BTreeMap<&str, &str>> = BTreeMap::new();
        let mut copies: BTreeMap<&ScopeKey, BTreeMap<&str, &str>> = BTreeMap::new();
        let mut branches: BTreeMap<&ScopeKey, BTreeMap<&str, &Branch>> = BTreeMap::new();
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

        Ok(())
    }
}

// The PostgreSQL transaction holds the probe's tables beside the engine's, committed with them.
impl ProbeTables for PgWrite {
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

    async fn write(&mut self, writes: &[ProbeWrite]) -> Result<(), StoreFault> {
        PgProbeTables::new(self.connection()).write(writes).await
    }
}
