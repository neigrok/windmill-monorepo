use std::env;
use std::process;

use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};

use crate::errors::LatencyError;

// An empty database of one scenario's beside the one SYNC_TEST_DATABASE_URL names, there until it is dropped.
pub struct ScratchDatabase {
    maintenance: PgConnectOptions,
    name: String,
}

impl ScratchDatabase {
    pub const VARIABLE: &str = "SYNC_TEST_DATABASE_URL";

    pub async fn new(scenario: &str) -> Result<Self, LatencyError> {
        let Ok(url) = env::var(Self::VARIABLE) else {
            return Err(LatencyError::Unset(Self::VARIABLE));
        };
        let maintenance: PgConnectOptions =
            url.parse().map_err(|error| LatencyError::Unparsed {
                variable: Self::VARIABLE,
                error,
            })?;

        let name = format!(
            "sync_pg_test_latency_{}_{}",
            scenario.replace('-', "_"),
            process::id()
        );
        let mut admin = PgConnection::connect_with(&maintenance).await?;
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await?;
        admin.close().await?;

        Ok(Self { maintenance, name })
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

    // Gone after what was built over it failed: that failure is the cause to tell, whether or not the drop succeeds.
    pub async fn drop_after(self, failure: LatencyError) -> LatencyError {
        let _undropped = self.drop().await;
        failure
    }
}
