use std::collections::BTreeMap;
use std::sync::Arc;

use binding::audit::LogAudit;
use binding::declarations::Declarations;
use binding::share_tables::{LogShareTable, WorkoutShareTable};
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_postgres::store::PgWrite;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_server::ports::store::{Account, Stored};

use crate::errors::{CopyError, Finding};
use crate::links::SourceLinks;
use crate::pulls::{PulledScopes, RecordName};
use crate::source::SourceGym;

// The copy read back in its own transaction before it commits, held to the pulls and the source, never to the import.
pub struct VerifyCopy<'c> {
    declarations: &'c Arc<Declarations>,
    source: &'c SourceGym,
    pulled: &'c PulledScopes,
}

impl<'c> VerifyCopy<'c> {
    pub fn new(
        declarations: &'c Arc<Declarations>,
        source: &'c SourceGym,
        pulled: &'c PulledScopes,
    ) -> VerifyCopy<'c> {
        VerifyCopy {
            declarations,
            source,
            pulled,
        }
    }

    // Every check is made before any finding stops the copy, so one rehearsal names them all.
    pub async fn run(&self, write: &mut PgWrite) -> Result<(), CopyError> {
        let mut findings = self.audit_digests(write).await?;
        findings.extend(self.compare_records(write).await?);
        findings.extend(self.compare_accounts(write).await?);
        findings.extend(self.audit_log(write).await?);
        findings.extend(self.compare_links(write).await?);

        if !findings.is_empty() {
            return Err(CopyError::WrittenOtherwise(findings));
        }
        Ok(())
    }

    // The library's own audit: each head beside the rows it sums, each row beside what the engine would keep of it.
    pub async fn audit_digests(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let mut audit = DigestAudit::new(write.read_own());
        while audit.next().await? {}

        let kept = audit.findings().kept().iter();
        let findings = kept.map(|finding| match finding.row() {
            Some(row) => {
                let id = String::from_utf8_lossy(row.id());
                let place = format!("{} {} {id}", finding.scope(), row.type_name());
                Finding::new(&place, finding.code())
            }
            None => Finding::new(finding.scope(), finding.code()),
        });
        Ok(findings.collect())
    }

    // Every head, row and spent id written, as the C++ server answered it and no other beside.
    pub async fn compare_records(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let written = write.read_own().find_all().await?;
        let mut findings = Vec::new();

        for (key, scope) in self.pulled.scopes() {
            let head = written.scopes().get(key).map(|head| (head.seq(), head.digest()));
            if head != Some((scope.seq(), scope.digest())) {
                let rule = "its head is not written as it was pulled";
                findings.push(Finding::new(key.as_str(), rule));
            }
        }
        let mut heads = written.scopes().keys();
        if let Some(other) = heads.find(|key| !self.pulled.scopes().contains_key(key)) {
            findings.push(Finding::new(other.as_str(), "was not pulled"));
        }

        let registry = self.declarations.registry();
        let mut written_rows: BTreeMap<(ScopeKey, RecordName), Canonical> = BTreeMap::new();
        for (address, row) in written.rows() {
            let id: &RecordId = address.key().id();
            let type_name = registry.type_decl_by_id(address.key().type_id()).name();
            let form = match row.stored_row().stored()? {
                Stored::Row(row) => row.full_form(),
                Stored::Spent(spent) => spent.thin_form(),
            };
            let name = RecordName::new(type_name, id);
            written_rows.insert((address.scope().clone(), name), form);
        }
        for (key, scope) in self.pulled.scopes() {
            for (name, row) in scope.rows() {
                let form = written_rows.remove(&(key.clone(), name.clone()));
                if form != Some(Canonical::new(row.json())) {
                    let rule = "is not written as it was pulled";
                    findings.push(Finding::record(key, name.type_name(), name.id(), rule));
                }
            }
        }
        for (key, name) in written_rows.keys() {
            let rule = "was not pulled";
            findings.push(Finding::record(key, name.type_name(), name.id(), rule));
        }

        Ok(findings)
    }

    // Every account written under the name the source holds, and no other account.
    pub async fn compare_accounts(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let written = write.read_own().find_all_accounts().await?;
        let mut written: BTreeMap<AccountId, Account> =
            written.into_iter().map(|account| (account.id().clone(), account)).collect();

        let mut findings = Vec::new();
        for scope in self.source.scopes().values() {
            let account = scope.account();
            if written.remove(account.id()).as_ref() != Some(account) {
                let place = format!("account {}", account.id().as_str());
                findings.push(Finding::new(
                    &place,
                    "is not written as the source holds it",
                ));
            }
        }
        for other in written.keys() {
            let place = format!("account {}", other.as_str());
            findings.push(Finding::new(&place, "holds no gym scope in the source"));
        }
        Ok(findings)
    }

    // Every alive record as gym reads it, and gym's own tables beside what those records make of them.
    pub async fn audit_log(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let log = LogAudit::new(
            Arc::clone(self.declarations),
            PgWorkouts::new(),
            PgSets::new(),
        );

        let mut findings = Vec::new();
        for (key, scope) in self.source.scopes() {
            let found = log.run(scope.account().id(), &mut write.read_own()).await?;
            findings.extend(found.unread().iter().map(Finding::from));

            let workouts =
                found.workouts().iter().filter_map(|found| found.rebuilt().or(found.held()));
            let sets = found.sets().iter().filter_map(|found| found.rebuilt().or(found.held()));
            let logged = workouts
                .map(|workout| ("session", workout.id().as_str()))
                .chain(sets.map(|set| ("set", set.id().as_str())));
            findings.extend(logged.map(|(type_name, id)| {
                let rule = "the log's tables hold it otherwise than its record";
                Finding::record(key, type_name, &format!("{id:?}"), rule)
            }));
        }
        Ok(findings)
    }

    // Every link as the service reads it back, with what it froze, beside what the source tells of it.
    pub async fn compare_links(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let links = self.source.links();
        let log_shares = PgLogShares::new(PgFrozenWorkouts::new());
        let mut accounts = links.owners();
        accounts.extend(self.source.scopes().values().map(|scope| scope.account().id()));

        let mut written = SourceLinks::new();
        let mut handle = write.read_own();
        for account in accounts {
            for share in PgWorkoutShares::new().find_all(&mut handle, account).await? {
                written.add_workout(account, &share);
            }
            for share in log_shares.find_all(&mut handle, account).await? {
                let frozen = log_shares.find_frozen(&mut handle, account, share.id()).await?;
                written.add_log(account, &share, &frozen);
            }
        }
        Ok(links.find_differences(&written))
    }
}
