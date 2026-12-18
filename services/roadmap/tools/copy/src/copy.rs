use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use binding::binding::RoadmapBinding;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::ids::TreeId;
use mcp::shapes::AppOrigin;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::batch::PgBatchWriter;
use sync_core::clock::EpochMs;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::store::{PgStore, PgWrite};
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::errors::CopyError;
use crate::projections::Projections;
use crate::rails::{RailsImport, RailsMap};
use crate::report::{CopyReport, Mode, Step};
use crate::source::{SourceDatabase, SourceSnapshot};
use crate::verification::cpp_answers::CppAnswers;
use crate::verification::service_reads::ServiceReads;
use crate::verification::verify_copy::VerifyCopy;

// Copies roadmap from the C++ server's database into the service's, as roadmap-service.md §9 lays out.
pub struct CopyRoadmap {
    source: SourceDatabase,
    target: Arc<PgStore>,
    binding: RoadmapBinding,
    answers: PathBuf,
    origin: AppOrigin,
    server_now: EpochMs,
}

impl CopyRoadmap {
    // The target is the service's store under the binding's own registry, which every record it reads is keyed by.
    pub fn new(
        source: SourceDatabase,
        target: PgConnectOptions,
        binding: RoadmapBinding,
        answers: PathBuf,
        origin: AppOrigin,
        server_now: EpochMs,
    ) -> CopyRoadmap {
        let pool = PgPoolOptions::new().max_connections(1);
        let target = PgStore::new(target, pool, Arc::clone(binding.registry()));

        CopyRoadmap {
            source,
            target: Arc::new(target),
            binding,
            answers,
            origin,
            server_now,
        }
    }

    // Each step passed or caught is told to the report; the target's transaction opens once the source is mapped.
    pub async fn run(&self, report: &mut CopyReport) -> Result<(), CopyError> {
        self.refuse_occupied().await.map_err(|error| report.stop(Step::Refuse, error))?;
        report.pass(Step::Refuse);

        let snapshot = self.source.read().await.map_err(|error| report.stop(Step::Read, error))?;
        let answers =
            CppAnswers::read(&self.answers).map_err(|error| report.stop(Step::Read, error))?;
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

        let rails = RailsMap::new(Arc::clone(self.binding.registry()));
        let import = rails.import(&snapshot).map_err(|error| report.stop(Step::Map, error))?;
        report.pass(Step::Map);

        let written = self.write(&rails, &import, &snapshot).await;
        let (mut write, projections, accounts) =
            written.map_err(|error| report.stop(Step::Write, error))?;
        report.project(projections.counts().clone());
        report.pass(Step::Write);

        let reads = ServiceReads::new(&self.target, self.binding.codec(), self.origin.clone());
        let verify = VerifyCopy::new(
            self.binding.registry(),
            &snapshot,
            &answers,
            &accounts,
            &reads,
        );
        verify.run(&mut write, report).await.map_err(|error| report.stop(Step::Verify, error))?;
        report.pass(Step::Verify);

        let ended = match report.mode() {
            Mode::Copy => write.commit(Batch::new()).await,
            Mode::Rehearsal => write.rollback().await,
        };
        ended.map_err(|fault| report.stop(Step::Commit, CopyError::from(fault)))?;
        report.pass(Step::Commit);

        Ok(())
    }

    // Refused where the target holds a scope or a row of roadmap's tables, read in a snapshot closed at once.
    pub async fn refuse_occupied(&self) -> Result<(), CopyError> {
        let mut read = self.target.read().await?;

        if read.scopes().holds_any().await? {
            return Err(CopyError::TargetHoldsScopes);
        }

        let held = PgBatchWriter::tables().count_rows(read.connection()).await?;
        if let Some((table, rows)) = held.into_iter().find(|(_, rows)| *rows > 0) {
            return Err(CopyError::TargetHoldsRows { table, rows });
        }

        Ok(())
    }

    // Opens the one transaction: the import, then roadmap's own tables; it comes back open for the verify step.
    pub async fn write(
        &self,
        rails: &RailsMap,
        import: &RailsImport,
        snapshot: &SourceSnapshot,
    ) -> Result<(PgWrite, Projections, Vec<StoredAccount>), CopyError> {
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

        Ok((write, projections, accounts))
    }
}
