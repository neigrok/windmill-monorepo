use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use binding::binding::RoadmapBinding;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::ids::{AccountId, TreeId};
use domain::plans::planned::{Caller, Grant};
use mcp::shapes::AppOrigin;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::batch::PgBatchWriter;
use sync_core::clock::EpochMs;
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::store::PgStore;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::errors::CopyError;
use crate::get_tree::{CppAnswers, ServiceAnswer};
use crate::projections::Projections;
use crate::rails::RailsMap;
use crate::report::{AuditCounts, CopyReport, Mode, ProjectedCounts, Step};
use crate::source::SourceDatabase;
use crate::verification::WrittenStore;

// Copies roadmap from the C++ server's database into the service's (roadmap-service.md §9): refuses a target that
// holds anything, reads the source in one snapshot, proves every digest, maps into the rails registry, writes the
// engine's part and roadmap's own tables in one transaction, and proves all of it there before it commits.
pub struct CopyRoadmap {
    source: SourceDatabase,
    target: PgStore,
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
            target,
            binding,
            answers,
            origin,
            server_now,
        }
    }

    // Each step it passes is told to the report, and the first that fails as where it stopped: one place turns any
    // step's failure into the report's word. Nothing is kept unless every step passed.
    pub async fn run(&self, report: &mut CopyReport) -> Result<(), CopyError> {
        let copied = self.take_steps(report).await;
        if let Err(error) = &copied {
            report.stop(error);
        }

        copied
    }

    async fn take_steps(&self, report: &mut CopyReport) -> Result<(), CopyError> {
        let tables = PgBatchWriter::tables();
        let mut write = self.target.maintain().await?;
        if write.scopes().holds_any().await? {
            return Err(CopyError::TargetHoldsScopes);
        }
        let held = tables.count_rows(write.connection()).await?;
        if let Some((table, rows)) = held.into_iter().find(|(_, rows)| *rows > 0) {
            return Err(CopyError::TargetHoldsRows { table, rows });
        }
        report.pass(Step::Refuse);

        let snapshot = self.source.read().await?;
        let answers = CppAnswers::read(&self.answers)?;
        for scope in snapshot.scopes() {
            for (type_name, counts) in scope.counts() {
                report.count(scope.key().as_str(), &type_name, counts);
            }
        }
        report.pass(Step::Read);

        for scope in snapshot.scopes() {
            let rebuilt = scope.rebuilt_digest();
            if rebuilt != scope.digest() {
                return Err(CopyError::Unproven {
                    scope: scope.key().clone(),
                    stored: scope.digest(),
                    rebuilt,
                });
            }
            report.prove(scope.key().as_str());
        }
        report.pass(Step::Prove);

        let rails = RailsMap::new(Arc::clone(self.binding.registry()));
        let import = rails.import(&snapshot)?;
        let import_text = import.text(rails.registry()).map_err(CopyError::ImportUnwritten)?;
        report.pass(Step::Map);

        let import_store = ImportStore::new(self.server_now);
        let (mut write, _) = import_store.run(write, &mut import_text.as_slice()).await?;

        let codec = self.binding.codec();
        let mut accounts = Vec::new();
        for owner in snapshot.owners() {
            let mut read = write.read_own();
            let account =
                StoredAccount::find(codec, &mut read, owner.id(), AccountRead::Roadmaps).await;
            let account = account.map_err(|cause| CopyError::UnreadAccount {
                owner: owner.id().as_str().into(),
                cause: cause.to_string(),
            })?;
            accounts.push(account);
        }
        let trees = snapshot.trees();
        let copied_trees: BTreeSet<TreeId> =
            trees.keys().filter_map(|tree| TreeId::new(tree).ok()).collect();
        let projections = Projections::new(&accounts, snapshot.ops(), &copied_trees)?;
        tables.write_rows(write.connection(), projections.batch()).await?;
        report.pass(Step::Write);

        let mut audit = DigestAudit::new(write.read_own());
        while audit.next().await? {}
        let audit_counts = AuditCounts::new(audit.scopes(), audit.rows(), audit.findings().found());
        report.audit(audit_counts);
        if audit.findings().found() > 0 {
            return Err(CopyError::AuditFound {
                findings: audit.findings().found(),
            });
        }

        let written = write.read_own().find_all().await?;
        let written = WrittenStore::new(rails.registry(), &written)?;
        let heads = import.heads();
        for scope in snapshot.scopes() {
            let Some(mapped) = heads.get(scope.key()) else {
                return Err(CopyError::HeadOtherwise {
                    scope: scope.key().clone(),
                    field: "key",
                });
            };
            written.check_scope(&rails, scope, mapped)?;
        }

        let batch = projections.batch();
        let put = BTreeMap::from([
            ("roadmap.activity", batch.activity().len()),
            ("roadmap.forks", batch.forks().len()),
            ("roadmap.listings", batch.listings().len()),
            ("roadmap.refreshes", 0),
        ]);
        let held = tables.count_rows(write.connection()).await?;
        for (table, put) in put {
            let held = held.get(table).copied().unwrap_or(0);
            if put as u64 != held {
                return Err(CopyError::ProjectedOtherwise { table, put, held });
            }
        }
        report.project(ProjectedCounts::new(
            batch.activity().len(),
            projections.dropped_ops(),
            batch.forks().len(),
            batch.listings().len(),
        ));

        let alive_trees: BTreeSet<&str> =
            trees.iter().filter(|(_, (_, alive))| *alive).map(|(tree, _)| *tree).collect();
        let answered_trees: BTreeSet<&str> = answers.answers().keys().map(String::as_str).collect();
        if let Some(unanswered) = alive_trees.difference(&answered_trees).next() {
            return Err(CopyError::NoAnswer {
                tree: (*unanswered).into(),
            });
        }
        if let Some(unasked) = answered_trees.difference(&alive_trees).next() {
            return Err(CopyError::UnaskedAnswer {
                tree: (*unasked).into(),
            });
        }

        let grants = [Grant::Read, Grant::Write, Grant::Delete];
        for (tree, answer) in answers.answers() {
            let Some((owner, _)) = trees.get(tree.as_str()) else {
                unreachable!("every answered tree is one the copy holds alive");
            };
            let caller = Caller::new(AccountId::new(owner.as_str()), &grants);

            let mut read = write.read_own();
            let arguments = answer.arguments();
            let answered =
                ServiceAnswer::read(codec, &mut read, &caller, arguments, &self.origin).await;
            let answered = answered.map_err(|cause| CopyError::ServiceRefused {
                tree: tree.as_str().into(),
                cause,
            })?;
            report.compare(tree, answered.find_differences(answer.expected()));
        }
        if !report.differences().is_empty() {
            return Err(CopyError::TreesDiffer {
                trees: report.compared_trees(),
                differences: report.differences().len(),
            });
        }
        report.pass(Step::Verify);

        match report.mode() {
            Mode::Copy => write.commit(Batch::new()).await?,
            Mode::Rehearsal => write.rollback().await?,
        }
        report.pass(Step::Commit);

        Ok(())
    }
}
