use std::collections::BTreeSet;

use sqlx::{AssertSqlSafe, Connection, PgPool, Row};

use crate::claims::PgClaims;
use crate::errors::MigrateError;

// The engine's schema: its tables, and the functions a lock pass, a bind and a feed page run.
pub const SYNC: Migrator = Migrator::new(
    "sync",
    &[
        Migration::new(1, "sync", include_str!("../migrations/0001_sync.sql")),
        Migration::new(
            2,
            "boot_and_visible",
            include_str!("../migrations/0002_boot_and_visible.sql"),
        ),
        Migration::new(
            3,
            "children",
            include_str!("../migrations/0003_children.sql"),
        ),
        Migration::new(
            4,
            "alive_rows",
            include_str!("../migrations/0004_alive_rows.sql"),
        ),
        Migration::new(
            5,
            "proven_texts",
            include_str!("../migrations/0005_proven_texts.sql"),
        ),
        Migration::new(
            6,
            "retention",
            include_str!("../migrations/0006_retention.sql"),
        ),
        Migration::new(
            7,
            "proven_texts_and_visibility",
            include_str!("../migrations/0007_proven_texts_and_visibility.sql"),
        ),
        Migration::new(
            8,
            "erased_accounts",
            include_str!("../migrations/0008_erased_accounts.sql"),
        ),
        Migration::new(
            9,
            "held_epoch",
            include_str!("../migrations/0009_held_epoch.sql"),
        ),
        Migration::new(10, "refs", include_str!("../migrations/0010_refs.sql")),
        Migration::new(
            11,
            "owned_refs",
            include_str!("../migrations/0011_owned_refs.sql"),
        ),
        Migration::new(
            12,
            "account_fences",
            include_str!("../migrations/0012_account_fences.sql"),
        ),
        Migration::new(
            13,
            "revision_budget",
            include_str!("../migrations/0013_revision_budget.sql"),
        ),
        Migration::new(
            14,
            "replaced_texts",
            include_str!("../migrations/0014_replaced_texts.sql"),
        ),
        Migration::new(
            15,
            "no_account_fences",
            include_str!("../migrations/0015_no_account_fences.sql"),
        ),
    ],
);

// Applies the engine's schema; a product service runs it before its own migrations.
pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    SYNC.run(pool).await
}

// One numbered, forward-only SQL file of a schema.
pub struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

impl Migration {
    pub const fn new(version: i64, name: &'static str, sql: &'static str) -> Self {
        Self { version, name, sql }
    }
}

// A schema's forward-only migrations, each applied once in its own transaction and recorded.
pub struct Migrator {
    schema: &'static str,
    migrations: &'static [Migration],
}

impl Migrator {
    pub const fn new(schema: &'static str, migrations: &'static [Migration]) -> Self {
        Self { schema, migrations }
    }

    // Locks are the session's, so a dropped session frees them; one migrator applies what is pending, alone.
    pub async fn run(&self, pool: &PgPool) -> Result<(), MigrateError> {
        let mut session = pool.acquire().await?.detach();

        sqlx::query("select pg_advisory_lock(hashtext('migrate'), hashtext($1))")
            .bind(self.schema)
            .execute(&mut session)
            .await?;

        let schema = self.schema;
        sqlx::raw_sql(AssertSqlSafe(format!(
            "create schema if not exists {schema};
             create table if not exists {schema}.migrations (
               version    bigint primary key,
               name       text not null,
               applied_at timestamptz not null default now()
             )"
        )))
        .execute(&mut session)
        .await?;

        let applied = sqlx::query(AssertSqlSafe(format!(
            "select version, name from {schema}.migrations order by version"
        )))
        .fetch_all(&mut session)
        .await?;

        let mut applied_versions = BTreeSet::new();
        for row in &applied {
            let version: i64 = row.try_get("version")?;
            let name: String = row.try_get("name")?;

            let Some(known) = self.migrations.iter().find(|known| known.version == version) else {
                return Err(MigrateError::Unknown { schema, version });
            };
            if known.name != name {
                return Err(MigrateError::Renamed {
                    schema,
                    version,
                    applied: name,
                    known: known.name,
                });
            }
            applied_versions.insert(version);
        }

        let pending: Vec<&Migration> = self
            .migrations
            .iter()
            .filter(|migration| !applied_versions.contains(&migration.version))
            .collect();
        let Some(first_pending) = pending.first() else {
            session.close().await?;
            return Ok(());
        };
        if !PgClaims::new(&mut session).take().await? {
            let version = first_pending.version;
            return Err(MigrateError::Claimed { schema, version });
        }

        for migration in pending {
            let mut transaction = session.begin().await?;

            sqlx::raw_sql(migration.sql).execute(&mut *transaction).await?;
            sqlx::query(AssertSqlSafe(format!(
                "insert into {schema}.migrations (version, name) values ($1, $2)"
            )))
            .bind(migration.version)
            .bind(migration.name)
            .execute(&mut *transaction)
            .await?;

            transaction.commit().await?;
        }

        PgClaims::new(&mut session).give_up().await?;
        session.close().await?;
        Ok(())
    }
}
