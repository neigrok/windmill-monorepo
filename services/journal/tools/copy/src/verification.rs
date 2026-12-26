use std::collections::BTreeMap;

use echoes::echo_page::BodyHash;
use product_journal::document::{Document, Source};
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgWrite;
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_server::ports::store::{Account, Stored};

use crate::errors::{CopyError, Finding};
use crate::pulls::{PulledScope, PulledScopes, RecordName};
use crate::source::SourceJournal;

// The copy read back in its own transaction before it commits, held to the pulls and the source, never to the import.
pub struct VerifyCopy<'c> {
    registry: &'c Registry,
    source: &'c SourceJournal,
    pulled: &'c PulledScopes,
}

impl<'c> VerifyCopy<'c> {
    // The pulls without the field the service has no place for.
    pub fn new(
        registry: &'c Registry,
        source: &'c SourceJournal,
        pulled: &'c PulledScopes,
    ) -> VerifyCopy<'c> {
        VerifyCopy {
            registry,
            source,
            pulled,
        }
    }

    // Every check is made before any finding stops the copy, so one rehearsal names them all.
    pub async fn run(&self, write: &mut PgWrite) -> Result<(), CopyError> {
        let mut findings = self.audit_digests(write).await?;
        findings.extend(self.compare_records(write).await?);
        findings.extend(self.compare_accounts(write).await?);
        findings.extend(self.compare_answers(write).await?);
        findings.extend(self.compare_echo_pages(write).await?);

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

    // Every head and row written, as the C++ server answered it and no other beside.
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

        let mut written_rows: BTreeMap<(ScopeKey, RecordName), Canonical> = BTreeMap::new();
        for (address, row) in written.rows() {
            let type_name = self.registry.type_decl_by_id(address.key().type_id()).name();
            let form = match row.stored_row().stored()? {
                Stored::Row(row) => row.full_form(),
                Stored::Spent(spent) => spent.thin_form(),
            };
            let name = RecordName::new(type_name, address.key().id());
            written_rows.insert((address.scope().clone(), name), form);
        }
        for (key, scope) in self.pulled.scopes() {
            for (name, row) in scope.rows() {
                let form = written_rows.remove(&(key.clone(), name.clone()));
                if form != Some(Canonical::new(row.json())) {
                    findings.push(Finding::record(
                        key,
                        name,
                        "is not written as it was pulled",
                    ));
                }
            }
        }
        for (key, name) in written_rows.keys() {
            findings.push(Finding::record(key, name, "was not pulled"));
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
            findings.push(Finding::new(&place, "holds no journal in the source"));
        }
        Ok(findings)
    }

    // Every answer about Echoes as it was given, and none of a person who gave none.
    pub async fn compare_answers(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let statement = "select account, is_on, answered_at from journal.echo_accounts";
        let written: Vec<(String, Option<bool>, Option<i64>)> =
            sqlx::query_as(statement).fetch_all(write.connection()).await.map_err(store_fault)?;
        let mut written: BTreeMap<String, (Option<bool>, Option<i64>)> = written
            .into_iter()
            .map(|(account, is_on, answered_at)| (account, (is_on, answered_at)))
            .collect();

        let mut findings = Vec::new();
        for (account, answer) in self.source.answers() {
            let answered_at = answer.answered_at().millis().cast_signed();
            let given = (Some(answer.is_on()), Some(answered_at));
            if written.remove(account.as_str()) != Some(given) {
                let place = format!("account {}", account.as_str());
                let rule = "its answer about Echoes is not written as it was given";
                findings.push(Finding::new(&place, rule));
            }
        }
        for other in written.keys() {
            let place = format!("account {other}");
            findings.push(Finding::new(&place, "gave no answer about Echoes"));
        }
        Ok(findings)
    }

    // Every page as Echoes knows it: which words, when they were saved, and that it is owed where there are any.
    pub async fn compare_echo_pages(&self, write: &mut PgWrite) -> Result<Vec<Finding>, CopyError> {
        let statement = "select account, day, body_hash, saved_at, state from journal.echo_pages";
        let written: Vec<(String, String, Vec<u8>, i64, String)> =
            sqlx::query_as(statement).fetch_all(write.connection()).await.map_err(store_fault)?;
        let mut written: BTreeMap<(String, String), (Vec<u8>, i64, String)> = written
            .into_iter()
            .map(|(account, day, body, saved_at, state)| ((account, day), (body, saved_at, state)))
            .collect();

        let mut findings = Vec::new();
        for (key, source) in self.source.scopes() {
            let rows = self.pulled.scopes().get(key).map(PulledScope::rows);
            let pages = rows.into_iter().flatten().filter(|(name, _)| name.is_page());
            for (name, row) in pages {
                let page = (
                    source.account().id().as_str().to_owned(),
                    row.id().to_owned(),
                );
                let document = Document::new(row.body().to_owned(), Source::Typed);
                let state = if document.has_writing() {
                    "due"
                } else {
                    "derived"
                };
                let body_hash = BodyHash::new(row.body()).bytes().to_vec();

                let expected = (
                    body_hash,
                    row.last_saved_at().cast_signed(),
                    state.to_owned(),
                );
                if written.remove(&page) != Some(expected) {
                    let rule = "Echoes does not know it as it was pulled";
                    findings.push(Finding::record(key, name, rule));
                }
            }
        }
        for (account, day) in written.keys() {
            let place = format!("account {account} page {day}");
            findings.push(Finding::new(
                &place,
                "Echoes knows it, and it was not pulled",
            ));
        }
        Ok(findings)
    }
}
