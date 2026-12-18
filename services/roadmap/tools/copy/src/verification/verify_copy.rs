use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use binding::stored_account::StoredAccount;
use domain::deeds::ActivityRow;
use domain::ids::AccountId;
use domain::plans::planned::{Caller, Grant};
use serde_json::Value;
use storage::activity::PgActivity;
use storage::forks::PgForks;
use storage::listings::PgListings;
use storage::refreshes::PgRefreshes;
use sync_core::declarations::registry::Registry;
use sync_postgres::store::PgWrite;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_server::ports::store::ScopeState;

use crate::errors::{CopyError, CppRead};
use crate::report::{AuditCounts, CopyReport, FindingPlace};
use crate::source::SourceSnapshot;
use crate::verification::activity_answer::ActivityAnswer;
use crate::verification::cpp_answers::CppAnswers;
use crate::verification::departures::Departures;
use crate::verification::expected_tables::ExpectedTables;
use crate::verification::service_reads::ServiceReads;
use crate::verification::written_store::WrittenStore;

// The verify step: the copy read back before it commits, held to the source and the C++ answers alone.
pub struct VerifyCopy<'c> {
    registry: &'c Arc<Registry>,
    snapshot: &'c SourceSnapshot,
    answers: &'c CppAnswers,
    accounts: &'c [StoredAccount],
    reads: &'c ServiceReads,
}

impl<'c> VerifyCopy<'c> {
    pub fn new(
        registry: &'c Arc<Registry>,
        snapshot: &'c SourceSnapshot,
        answers: &'c CppAnswers,
        accounts: &'c [StoredAccount],
        reads: &'c ServiceReads,
    ) -> VerifyCopy<'c> {
        VerifyCopy {
            registry,
            snapshot,
            answers,
            accounts,
            reads,
        }
    }

    // Every check in turn; every read is compared before any difference stops it, so the report names them all.
    pub async fn run(&self, write: &mut PgWrite, report: &mut CopyReport) -> Result<(), CopyError> {
        self.audit_digests(write, report).await?;
        self.check_engine_store(write, report).await?;
        self.check_owners(write, report).await?;
        self.check_own_tables(write, report).await?;

        self.compare_get_tree(write, report).await?;
        self.compare_list_trees(write, report).await?;
        self.compare_activity(write, report).await?;
        self.compare_gallery(write, report).await?;

        report.check_compared(CppRead::GetTree)?;
        report.check_compared(CppRead::ListTrees)?;
        report.check_compared(CppRead::Activity)?;
        report.check_compared(CppRead::Gallery)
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

    // Roadmap's own tables read back through their repositories, held to the expectation built apart.
    pub async fn check_own_tables(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let expected = ExpectedTables::new(self.snapshot, self.answers);

        let activity = PgActivity::new().find_all(write.connection()).await?;
        expected.check_activity(&activity)?;
        report.hold("roadmap.activity", activity.len());

        let forks = PgForks::new().find_all(write.connection()).await?;
        expected.check_forks(&forks)?;
        report.hold("roadmap.forks", forks.len());

        let listings = PgListings::new().find_all(write.connection()).await?;
        expected.check_listings(&listings)?;
        report.hold("roadmap.listings", listings.len());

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

    // Each alive tree's `get_tree`, page by page, as its owner reads it over MCP.
    pub async fn compare_get_tree(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let trees = self.snapshot.trees();
        let alive: BTreeSet<&str> = trees
            .iter()
            .filter(|(_, scope)| scope.state() == ScopeState::Alive)
            .map(|(tree, _)| *tree)
            .collect();
        VerifyCopy::check_answered(CppRead::GetTree, &alive, self.answers.get_tree())?;

        for (tree, answer) in self.answers.get_tree() {
            let Some(scope) = trees.get(tree.as_str()) else {
                unreachable!("every tree answered is one the copy holds alive");
            };
            let caller = VerifyCopy::owner_caller(scope.owner().as_str());

            let answered = self
                .reads
                .get_tree(&mut write.read_own(), &caller, tree, answer.arguments())
                .await?;
            let expected = Value::Array(answer.pages().to_vec());
            let paths = CppAnswers::find_differences(&expected, &Value::Array(answered));
            report.compare(CppRead::GetTree, tree, paths);
        }

        Ok(())
    }

    // Each owner's list_trees over MCP; a proven departure of the C++ answer is told apart.
    pub async fn compare_list_trees(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let owners: BTreeSet<&str> = self
            .snapshot
            .trees()
            .values()
            .filter(|scope| scope.state() == ScopeState::Alive)
            .map(|scope| scope.owner().as_str())
            .collect();
        VerifyCopy::check_answered(CppRead::ListTrees, &owners, self.answers.list_trees())?;

        let departures = Departures::new(self.answers);

        for (owner, answer) in self.answers.list_trees() {
            let caller = VerifyCopy::owner_caller(owner);

            let answered =
                self.reads.list_trees(&mut write.read_own(), &caller, answer.arguments()).await?;
            let expected = Value::Array(answer.pages().to_vec());
            let answered = Value::Array(answered);

            let mut differences = Vec::new();
            for path in CppAnswers::find_differences(&expected, &answered) {
                match departures.explain_list_trees(&path, &expected, &answered) {
                    Some(reason) => report.depart(CppRead::ListTrees, owner, &path, reason),
                    None => differences.push(path),
                }
            }
            report.compare(CppRead::ListTrees, owner, differences);
        }

        Ok(())
    }

    // Each alive tree's activity, held to the rows written for it.
    pub async fn compare_activity(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let alive: BTreeSet<&str> = self
            .snapshot
            .trees()
            .iter()
            .filter(|(_, scope)| scope.state() == ScopeState::Alive)
            .map(|(tree, _)| *tree)
            .collect();
        VerifyCopy::check_answered(CppRead::Activity, &alive, self.answers.activity())?;

        let written = PgActivity::new().find_all(write.connection()).await?;
        let mut by_tree: BTreeMap<String, Vec<&ActivityRow>> = BTreeMap::new();
        for row in &written {
            by_tree.entry(row.tree().text()).or_default().push(row);
        }

        for (tree, answer) in self.answers.activity() {
            let rows = by_tree.get(tree).cloned().unwrap_or_default();
            let paths = ActivityAnswer::new(tree, answer)?.find_differences(&rows);
            report.compare(CppRead::Activity, tree, paths);
        }

        Ok(())
    }

    // The whole gallery as nobody and each owner saw it, its pages as one; its count is the public listings written.
    pub async fn compare_gallery(
        &self,
        write: &mut PgWrite,
        report: &mut CopyReport,
    ) -> Result<(), CopyError> {
        let mut askers: BTreeSet<&str> = self
            .snapshot
            .trees()
            .values()
            .filter(|scope| scope.state() == ScopeState::Alive)
            .map(|scope| scope.owner().as_str())
            .collect();
        askers.insert(CppAnswers::ANONYMOUS);
        VerifyCopy::check_answered(CppRead::Gallery, &askers, self.answers.gallery())?;

        for (asker, pages) in self.answers.gallery() {
            let count =
                pages.first().and_then(|page| page.get("count")).cloned().unwrap_or(Value::Null);
            let entries: Vec<Value> = pages
                .iter()
                .filter_map(|page| page.get("entries")?.as_array())
                .flatten()
                .cloned()
                .collect();
            let expected = serde_json::json!({"count": count, "entries": entries});

            let asker_id = match asker.as_str() {
                CppAnswers::ANONYMOUS => None,
                account => Some(AccountId::new(account)),
            };
            let answered =
                self.reads.gallery(write.connection(), asker_id.as_ref(), self.accounts).await?;
            let paths = CppAnswers::find_differences(&expected, &answered);
            report.compare(CppRead::Gallery, asker, paths);
        }

        Ok(())
    }

    // The caller a roadmap's owner reads it as over MCP, with every grant a key of theirs holds.
    pub fn owner_caller(owner: &str) -> Caller {
        Caller::new(
            AccountId::new(owner),
            &[Grant::Read, Grant::Write, Grant::Delete],
        )
    }

    // Refused where the answers lack one for a key the copy holds, or hold one for a key it does not.
    pub fn check_answered<T>(
        read: CppRead,
        held: &BTreeSet<&str>,
        answered: &BTreeMap<String, T>,
    ) -> Result<(), CopyError> {
        if let Some(unanswered) = held.iter().find(|key| !answered.contains_key(**key)) {
            return Err(CopyError::NoAnswer {
                read,
                key: (*unanswered).into(),
            });
        }
        if let Some(unasked) = answered.keys().find(|key| !held.contains(key.as_str())) {
            return Err(CopyError::UnaskedAnswer {
                read,
                key: unasked.as_str().into(),
            });
        }

        Ok(())
    }
}
