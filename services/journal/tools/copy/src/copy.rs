use std::sync::Arc;

use binding::binding::JournalBinding;
use binding::declarations::JournalType;
use binding::errors::BindError;
use binding::page_codec::PageCodec;
use echoes::ports::BatchWriter;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::echo_tables::PgEchoTables;
use storage::schema::MIGRATOR;
use sync_core::clock::EpochMs;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgStore, PgWrite};
use sync_server::ports::product::TypeTable;
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::errors::{CopyError, StartError};
use crate::import::JournalImport;
use crate::pulls::PulledScopes;
use crate::report::{CopyReport, Step};
use crate::source::SourceDatabase;
use crate::verification::VerifyCopy;

// Copies the journal from the C++ server, by its own answers to a pull, into a new database it makes the service's.
pub struct CopyJournal {
    source: SourceDatabase,
    target: PgStore,
    binding: JournalBinding,
    codec: PageCodec,
    server_now: EpochMs,
}

impl CopyJournal {
    pub fn new(
        source: PgConnectOptions,
        target: PgConnectOptions,
        server_now: EpochMs,
    ) -> Result<CopyJournal, StartError> {
        let binding = JournalBinding::new().map_err(StartError::Registry)?;
        let registry = Arc::clone(binding.registry());
        let declarations = TypeTable::<JournalType>::new(JournalBinding::PRODUCT, registry);
        let declarations = declarations.map_err(BindError::Binding);
        let codec = PageCodec::new(Arc::new(declarations.map_err(StartError::Registry)?));

        let pool = PgPoolOptions::new().max_connections(1);
        let target = PgStore::new(target, pool, Arc::clone(binding.registry()));

        Ok(CopyJournal {
            source: SourceDatabase::new(source),
            target,
            binding,
            codec,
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

        report.enter(Step::Prove);
        source.prove(&pulled)?;

        report.enter(Step::Map);
        let (type_name, field) = JournalImport::RETIRED;
        let kept = pulled.without_register(type_name, field);
        let import = JournalImport::new(self.binding.registry(), &self.codec, &source, &kept)?;
        report.map(&pulled, &kept, &import);

        report.enter(Step::Write);
        let mut write = self.write(&import).await?;

        report.enter(Step::Verify);
        let verify = VerifyCopy::new(self.binding.registry(), &source, &kept);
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

    // The engine's part through its import, which takes an empty store alone, then what Echoes knows of it.
    pub async fn write(&self, import: &JournalImport<'_>) -> Result<PgWrite, CopyError> {
        let text = import.text().map_err(CopyError::ImportUnwritten)?;
        let write = self.target.maintain().await?;
        let engine = ImportStore::new(self.server_now);
        let (mut write, _) = engine.run(write, &mut text.as_slice()).await?;

        PgEchoTables::new().write(&mut write.read_own(), import.echoes()).await?;
        Ok(write)
    }
}
