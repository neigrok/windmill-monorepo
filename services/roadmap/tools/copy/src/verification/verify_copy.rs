use std::collections::BTreeMap;
use std::sync::Arc;

use storage::activity::PgActivity;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use sync_core::declarations::registry::Registry;
use sync_postgres::store::PgWrite;
use sync_postgres::tools::audit_digests::DigestAudit;

use crate::errors::CopyError;
use crate::report::{AuditCounts, CopyReport, FindingPlace};
use crate::source::SourceSnapshot;
use crate::verification::expected_tables::ExpectedTables;
use crate::verification::written_store::WrittenStore;

// The verify step: the copy read back before it commits, held to the source alone.
pub struct VerifyCopy<'c> {
    registry: &'c Arc<Registry>,
    snapshot: &'c SourceSnapshot,
}

impl<'c> VerifyCopy<'c> {
    pub fn new(registry: &'c Arc<Registry>, snapshot: &'c SourceSnapshot) -> VerifyCopy<'c> {
        VerifyCopy { registry, snapshot }
    }

    pub async fn run(&self, write: &mut PgWrite, report: &mut CopyReport) -> Result<(), CopyError> {
        self.audit_digests(write, report).await?;
        self.check_engine_store(write, report).await?;
        self.check_owners(write, report).await?;
        self.check_own_tables(write, report).await
    }

    // The store's own audit over everything written: each head's digest, counters, clock and open beside its rows.
    pub async fn audit_digests(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let mut audit = DigestAudit::new(write.read_own());
        while audit.next().await? {}

        let findings = audit.findings();
        let places = findings
            .kept()
            .iter()
            .map(|finding| {
                let row = finding.row().map(|mark| {
                    (
                        mark.type_name(),
                        String::from_utf8_lossy(mark.id()).into_owned(),
                    )
                });
                FindingPlace::new(
                    finding.scope(),
                    row.as_ref().map(|(type_name, id)| (*type_name, id.as_str())),
                    finding.code(),
                )
            })
            .collect();
        report.audit(AuditCounts::new(
            audit.scopes(),
            audit.rows(),
            findings.found(),
            places,
        ));
        if findings.found() > 0 {
            return Err(CopyError::AuditFound {
                findings: findings.found(),
            });
        }

        Ok(())
    }

    // Every head, row, spent id and revision written, held to the C++ server's own.
    pub async fn check_engine_store(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let written = write.read_own().find_all().await?;
        let written = WrittenStore::new(self.registry, &written)?;

        written.check_scopes(self.snapshot.scopes())?;
        report.hold("sync.scopes", self.snapshot.scopes().len());

        Ok(())
    }

    // Every account written, by id and name, held to the source's users.
    pub async fn check_owners(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let written = write.read_own().find_all_accounts().await?;
        let written: BTreeMap<&str, &str> =
            written.iter().map(|account| (account.id().as_str(), account.name())).collect();

        let read: BTreeMap<&str, &str> = self
            .snapshot
            .owners()
            .iter()
            .map(|owner| (owner.id().as_str(), owner.name()))
            .collect();
        for (owner, name) in &read {
            let otherwise = |field: &'static str| CopyError::OwnerOtherwise {
                owner: (*owner).into(),
                field,
            };
            match written.get(owner) {
                None => return Err(otherwise("id")),
                Some(written_name) if written_name != name => return Err(otherwise("name")),
                Some(_) => {}
            }
        }
        if let Some(other) = written.keys().find(|owner| !read.contains_key(*owner)) {
            return Err(CopyError::OwnerOtherwise {
                owner: (*other).into(),
                field: "id",
            });
        }
        report.hold("sync.accounts", written.len());

        Ok(())
    }

    // Activity and forks read back and held to the source. A listing has no source: the service works it out again.
    pub async fn check_own_tables(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let expected = ExpectedTables::new(self.snapshot);

        let activity = PgActivity::new().find_all(write.connection()).await?;
        expected.check_activity(&activity)?;
        report.hold("roadmap.activity", activity.len());

        let forks = PgForks::new().find_all(write.connection()).await?;
        expected.check_forks(&forks)?;
        report.hold("roadmap.forks", forks.len());

        let refreshes = PgRefreshes::new().count(write.connection()).await?;
        if refreshes > 0 {
            return Err(CopyError::ProjectedOtherwise {
                table: "roadmap.refreshes",
                key: refreshes.to_string().into(),
                field: "row".into(),
            });
        }

        Ok(())
    }
}
