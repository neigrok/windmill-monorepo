use std::collections::BTreeSet;
use std::sync::Arc;

use binding::binding::RoadmapBinding;
use binding::stored_account::{AccountRead, StoredAccount};
use product_roadmap::ids::TreeId;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::batch::PgBatchWriter;
use storage::schema::MIGRATOR;
use sync_core::clock::EpochMs;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgStore, PgWrite};
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::errors::CopyError;
use crate::projections::Projections;
use crate::rails::{RailsImport, RailsMap};
use crate::report::{CopyReport, Step};
use crate::source::{SourceDatabase, SourceSnapshot};
use crate::verification::verify_copy::VerifyCopy;

// Copies roadmap from the C++ server's database into the service's.
pub struct CopyRoadmap {
    source: SourceDatabase,
    target: PgStore,
    binding: RoadmapBinding,
    server_now: EpochMs,
}

impl CopyRoadmap {
    // The target is the service's store under the binding's own registry, which every record it reads is keyed by.
    pub fn new(
        source: SourceDatabase,
        target: PgConnectOptions,
        binding: RoadmapBinding,
        server_now: EpochMs,
    ) -> CopyRoadmap {
        let pool = PgPoolOptions::new().max_connections(1);
        let target = PgStore::new(target, pool, Arc::clone(binding.registry()));

        CopyRoadmap {
            source,
            target,
            binding,
            server_now,
        }
    }

    // Each step passed or caught is told to the report; the target's transaction opens once the source is mapped.
    pub async fn run(&self, report: &mut CopyReport) -> Result<(), CopyError> {
        self.open().await.map_err(|error| report.stop(Step::Open, error))?;
        report.pass(Step::Open);

        let snapshot = self.source.read().await.map_err(|error| report.stop(Step::Read, error))?;
        for scope in snapshot.scopes() {
            for (type_name, counts) in scope.counts() {
                report.count(scope.key().as_str(), &type_name, counts);
            }
        }
        report.pass(Step::Read);

        for scope in snapshot.scopes() {
            scope.prove().map_err(|error| report.stop(Step::Prove, error))?;
            report.prove(scope.key().as_str());
        }
        report.pass(Step::Prove);

        let rails = RailsMap::new(Arc::clone(self.binding.registry()), self.server_now);
        let import = rails.import(&snapshot).map_err(|error| report.stop(Step::Map, error))?;
        report.pass(Step::Map);

        let written = self.write(&rails, &import, &snapshot).await;
        let (mut write, projections) = written.map_err(|error| report.stop(Step::Write, error))?;
        report.project(projections.counts().clone());
        report.pass(Step::Write);

        let verify = VerifyCopy::new(self.binding.registry(), &snapshot);
        verify.run(&mut write, report).await.map_err(|error| report.stop(Step::Verify, error))?;
        report.pass(Step::Verify);

        let committed = write.commit(Batch::new()).await;
        committed.map_err(|fault| report.stop(Step::Commit, CopyError::from(fault)))?;
        report.pass(Step::Commit);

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

    // Opens the one transaction: the import, then roadmap's own tables; it comes back open for the verify step.
    pub async fn write(
        &self,
        rails: &RailsMap,
        import: &RailsImport,
        snapshot: &SourceSnapshot,
    ) -> Result<(PgWrite, Projections), CopyError> {
        let import_text = import.text(rails.registry()).map_err(CopyError::ImportUnwritten)?;
        let write = self.target.maintain().await?;
        let (mut write, imported) =
            ImportStore::new(self.server_now).run(write, &mut import_text.as_slice()).await?;

        let totals = imported.totals();
        let read = [
            (
                "accounts",
                snapshot.owners().len() as u64,
                totals.accounts(),
            ),
            ("scopes", snapshot.scopes().len() as u64, totals.scopes()),
        ];
        if let Some((entries, read, imported)) =
            read.into_iter().find(|(_, read, imported)| read != imported)
        {
            return Err(CopyError::ImportedOtherwise {
                entries,
                read,
                imported,
            });
        }

        let codec = self.binding.codec();
        let mut accounts = Vec::new();
        for owner in snapshot.owners() {
            let found = StoredAccount::find(
                codec,
                &mut write.read_own(),
                owner.id(),
                AccountRead::Roadmaps,
            )
            .await;
            let account = found.map_err(|cause| CopyError::UnreadAccount {
                owner: owner.id().as_str().into(),
                cause: cause.to_string(),
            })?;
            accounts.push(account);
        }

        let mut trees = BTreeSet::new();
        for tree in snapshot.trees().into_keys() {
            let Ok(tree) = TreeId::new(tree) else {
                unreachable!("a tree scope's key names a tree id");
            };
            trees.insert(tree);
        }
        let projections = Projections::new(&accounts, snapshot.ops(), &trees)?;
        PgBatchWriter::tables().write_rows(write.connection(), projections.batch()).await?;

        Ok((write, projections))
    }
}
