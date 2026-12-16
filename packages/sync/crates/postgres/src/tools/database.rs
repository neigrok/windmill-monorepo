use std::env;
use std::future::Future;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::composition::Composition;
use tokio::runtime;

use crate::errors::CommandError;
use crate::store::PgStore;

// The database a tool's operator names in the environment, since a process list shows every argument.
pub struct ToolDatabase {
    connect: PgConnectOptions,
}

impl ToolDatabase {
    pub const VARIABLE: &str = "DATABASE_URL";

    pub fn new() -> Result<Self, CommandError> {
        let Ok(url) = env::var(Self::VARIABLE) else {
            return Err(CommandError::NoDatabase);
        };

        // The address may hold a password, so what is wrong with it is not repeated.
        let Ok(connect) = PgConnectOptions::from_str(&url) else {
            return Err(CommandError::NotADatabase);
        };
        Ok(Self { connect })
    }

    // A tool works by one session at a time, and keeps none once it ends.
    pub fn pool(&self) -> PgPool {
        PgPoolOptions::new().max_connections(1).connect_lazy_with(self.connect.clone())
    }

    // The store as the service of this composition serves it.
    pub fn store(&self, composition: &Path) -> Result<PgStore, CommandError> {
        let composition = Composition::load(composition).map_err(CommandError::Composition)?;
        let registry = Arc::new(composition.registry().clone());
        let pool = PgPoolOptions::new().max_connections(1);
        Ok(PgStore::new(self.connect.clone(), pool, registry))
    }

    // A tool's work run to its end, on a runtime of its own.
    pub fn block_on<T>(
        work: impl Future<Output = Result<T, CommandError>>,
    ) -> Result<T, CommandError> {
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(CommandError::Runtime)?;
        runtime.block_on(work)
    }
}
