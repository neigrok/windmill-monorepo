use std::process;

use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};

use crate::errors::LatencyError;

// An empty database of one scenario's beside the server's database that `maintenance` names, there until
// it is dropped.
pub struct ScratchDatabase {
    maintenance: PgConnectOptions,
    name: String,
}

impl ScratchDatabase {
    pub async fn new(maintenance: &PgConnectOptions, scenario: &str) -> Result<Self, LatencyError> {
        let name = format!("sync_pg_test_latency_{scenario}_{}", process::id());
        let mut admin = PgConnection::connect_with(maintenance).await?;
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await?;
        admin.close().await?;

        Ok(Self {
            maintenance: maintenance.clone(),
            name,
        })
    }

    pub fn options(&self) -> PgConnectOptions {
        self.maintenance.clone().database(&self.name)
    }

    // Gone, with every session still on it.
    pub async fn drop(self) -> Result<(), LatencyError> {
        let mut admin = PgConnection::connect_with(&self.maintenance).await?;
        let drop = format!("drop database if exists {} with (force)", self.name);
        admin.execute(AssertSqlSafe(drop)).await?;
        admin.close().await?;
        Ok(())
    }
}
