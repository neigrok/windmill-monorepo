use std::sync::Arc;

use binding::audit::LogAudit;
use binding::binding::GymBinding;
use binding::log_tables::{SetTable, WorkoutRow, WorkoutTable};
use binding::share_tables::{LogShareTable, WorkoutShareTable};
use product_gym::workout::LoggedSet;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::schema::MIGRATOR;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_core::clock::EpochMs;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgStore, PgWrite};
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::errors::{CopyError, StartError};
use crate::import::GymImport;
use crate::links::GymLinks;
use crate::pulls::PulledScopes;
use crate::report::{CopyReport, Step};
use crate::source::{SourceDatabase, SourceGym};
use crate::verification::VerifyCopy;

// Copies gym from the C++ server, by its own answers to a pull, into the service's empty database.
pub struct CopyGym {
    source: SourceDatabase,
    target: PgStore,
    binding: GymBinding,
    server_now: EpochMs,
}

impl CopyGym {
    pub fn new(
        source: PgConnectOptions,
        target: PgConnectOptions,
        server_now: EpochMs,
    ) -> Result<CopyGym, StartError> {
        let binding = GymBinding::new().map_err(StartError::Registry)?;
        let pool = PgPoolOptions::new().max_connections(1);
        let target = PgStore::new(target, pool, Arc::clone(binding.registry()));

        Ok(CopyGym {
            source: SourceDatabase::new(source),
            target,
            binding,
            server_now,
        })
    }

    // The report names the step it is in; the target's one transaction opens once every record is read and proven.
    pub async fn run(&self, pulls: &[u8], report: &mut CopyReport) -> Result<(), CopyError> {
        report.enter(Step::Open);
        self.open().await?;

        report.enter(Step::Read);
        let pulled = PulledScopes::read(pulls)?;
        let source = self.source.read().await?;
        report.tell_unstamped(source.unstamped());
        report.tell_links(source.links());

        report.enter(Step::Prove);
        source.prove(&pulled)?;
        report.prove(&pulled);

        report.enter(Step::Map);
        let import = GymImport::new(self.binding.registry(), &source, &pulled)?;
        let links = GymLinks::new(source.links())?;

        report.enter(Step::Write);
        let mut write = self.write(&import, &links, &source).await?;

        report.enter(Step::Verify);
        let verify = VerifyCopy::new(self.binding.declarations(), &source, &pulled);
        verify.run(&mut write).await?;

        report.enter(Step::Commit);
        write.commit(Batch::new()).await?;
        Ok(())
    }

    // The target made the service's store as its first start makes it; one that was made before is refused.
    pub async fn open(&self) -> Result<(), CopyError> {
        migrate(self.target.pool()).await?;
        MIGRATOR.run(self.target.pool()).await?;

        let created = self.target.create().await?;
        if !created {
            return Err(CopyError::TargetUsed);
        }
        Ok(())
    }

    // The engine's part by its import, which takes an empty store alone, the log from the rows it holds, then the links.
    pub async fn write(
        &self,
        import: &GymImport<'_>,
        links: &GymLinks,
        source: &SourceGym,
    ) -> Result<PgWrite, CopyError> {
        let text = import.text().map_err(CopyError::ImportUnwritten)?;
        let write = self.target.maintain().await?;
        let import = ImportStore::new(self.server_now);
        let (mut write, _) = import.run(write, &mut text.as_slice()).await?;

        let log = LogAudit::new(
            Arc::clone(self.binding.declarations()),
            PgWorkouts::new(),
            PgSets::new(),
        );
        for scope in source.scopes().values() {
            let account = scope.account().id();
            let mut handle = write.read_own();

            let workouts: Vec<WorkoutRow> = log.rebuild(account, &mut handle).await?;
            PgWorkouts::new().put(&mut handle, account, &workouts).await?;

            let sets: Vec<LoggedSet> = log.rebuild(account, &mut handle).await?;
            PgSets::new().put(&mut handle, account, &sets).await?;
        }

        let mut handle = write.read_own();
        for (account, share) in links.workouts() {
            PgWorkoutShares::new().put(&mut handle, account, share).await?;
        }
        let log_shares = PgLogShares::new(PgFrozenWorkouts::new());
        for (account, share, frozen) in links.logs() {
            log_shares.add(&mut handle, account, share, frozen).await?;
        }
        Ok(write)
    }
}
