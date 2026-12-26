use std::collections::BTreeMap;
use std::io;

use binding::errors::CodecError;
use binding::page_codec::PageCodec;
use echoes::batch::EchoBatch;
use echoes::echo_account::EchoAccount;
use echoes::echo_page::EchoPage;
use echoes::ids::AccountId as EchoAccountId;
use product_journal::clock::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::id::{ScopeKey, ScopePlace};
use sync_core::row::Row;
use sync_postgres::import::form::{HeldCounts, ImportEntry, ImportWriter, ImportedScope};
use sync_postgres::scope_sums::ScopeSums;
use sync_server::ports::store::{ScopeHead, Stored};

use crate::errors::{CopyError, Finding};
use crate::pulls::{PulledRow, PulledScope, PulledScopes};
use crate::source::SourceJournal;

// Proven pulls as the service reads them: the engine's records, and what Echoes knows of their pages and their writers.
pub struct JournalImport<'r> {
    registry: &'r Registry,
    entries: Vec<ImportEntry>,
    echoes: EchoBatch,
}

impl<'r> JournalImport<'r> {
    // The one field of version 16 that this registry lacks: which device's page the C++ server took last.
    pub const RETIRED: (&'static str, &'static str) = ("page", "documentStamp");

    // Each account, then each scope's head and rows, in the import's order; or every row the service would refuse.
    pub fn new(
        registry: &'r Registry,
        codec: &PageCodec,
        source: &SourceJournal,
        pulled: &PulledScopes,
    ) -> Result<JournalImport<'r>, CopyError> {
        let accounts = source.scopes().values().map(|scope| scope.account().clone());
        let mut entries: Vec<ImportEntry> = accounts.map(ImportEntry::Account).collect();

        let mut echoes = EchoBatch::new();
        for (account, answer) in source.answers() {
            let unasked = EchoAccount::first(EchoAccountId::new(account.as_str()));
            if let Some(answered) = unasked.hear(*answer) {
                echoes.save_account(answered);
            }
        }

        let mut findings = Vec::new();
        for (key, scope) in pulled.scopes() {
            let mut rows = Vec::new();
            for (name, pulled_row) in scope.rows() {
                match JournalImport::read_row(registry, pulled_row) {
                    Ok(row) => rows.push(row),
                    Err(rule) => findings.push(Finding::record(key, name, &rule)),
                }
            }

            for row in &rows {
                match JournalImport::echo_page(codec, key, row) {
                    Ok(Some(page)) => echoes.save_page(page),
                    Ok(None) => {}
                    Err(error) => findings.push(Finding::from(&error)),
                }
            }

            let head = JournalImport::scope_head(registry, key, scope, &rows);
            entries.push(ImportEntry::Scope(head));
            entries.extend(rows.into_iter().map(|row| ImportEntry::Record(Stored::Row(row))));
        }

        if !findings.is_empty() {
            return Err(CopyError::Unmapped(findings));
        }
        Ok(JournalImport {
            registry,
            entries,
            echoes,
        })
    }

    // The row as the registry reads it, or the rule it breaks: named here, since an import quotes the value.
    pub fn read_row(registry: &Registry, row: &PulledRow) -> Result<Row, String> {
        let read = Row::decode(registry, row.json()).map_err(|error| match error.place() {
            "" => "it cannot be read as a row".to_owned(),
            place => format!("its {place} cannot be read"),
        })?;
        let record = read.record();
        if let Some((part, field)) = record.undeclared_fields().next() {
            return Err(format!("{}.{field} is not declared", part.name()));
        }
        let refused = record
            .lattices()
            .registers()
            .find(|(field, held)| registry.check_field_value(field, held.value()).is_err());
        if let Some((field, _)) = refused {
            return Err(format!("f.{} holds a value outside its rule", field.name()));
        }

        Ok(read)
    }

    // What Echoes would know of the page had it been told of its last save when that was made, or none of another record.
    pub fn echo_page(
        codec: &PageCodec,
        scope: &ScopeKey,
        row: &Row,
    ) -> Result<Option<EchoPage>, CodecError> {
        let ScopePlace::Product { account, .. } = scope.place() else {
            unreachable!("a pulled scope is a product's, as it is the source's");
        };

        let page = codec.page(scope, row)?;
        Ok(page.map(|(day, document)| {
            let account = EchoAccountId::new(account.as_str());
            EchoPage::first(account, day, &document, EpochMillis::new(row.ru().get()))
        }))
    }

    // The head at the seq pulled, the rest of it summed from the rows: its digest, its counters, `open` and its clock.
    pub fn scope_head(
        registry: &Registry,
        key: &ScopeKey,
        scope: &PulledScope,
        rows: &[Row],
    ) -> ImportedScope {
        let ScopePlace::Product { account, product } = key.place() else {
            unreachable!("a pulled scope is a product's, as it is the source's");
        };
        let mut sums = ScopeSums::new(registry);
        for row in rows {
            sums.add(row.record(), row.page_form().hash());
        }

        let head = ScopeHead::product(account, product).with_seq(scope.seq());
        let held = HeldCounts::new().with_rows(rows.len() as u64);
        ImportedScope::new(sums.summed_head(head), held)
    }

    pub fn text(&self) -> io::Result<Vec<u8>> {
        let mut writer = ImportWriter::new(Vec::new(), self.registry);
        for entry in &self.entries {
            writer.write(entry)?;
        }
        writer.finish()
    }

    pub fn echoes(&self) -> &EchoBatch {
        &self.echoes
    }

    // How many of each account's pages Echoes is owed a look at.
    pub fn owed_counts(&self) -> BTreeMap<EchoAccountId, u64> {
        let mut counts = BTreeMap::new();
        for page in self.echoes.pages().values().filter(|page| page.cause().is_some()) {
            *counts.entry(page.account().clone()).or_default() += 1;
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use binding::binding::JournalBinding;
    use binding::declarations::JournalType;
    use echoes::derivation::DueAccount;
    use echoes::echo_account::EchoesAnswer;
    use echoes::echo_page::CutFrom;
    use echoes::rules::SelectionRules;
    use echoes::versions::{EmbedVersion, PipelineVersions};
    use echoes::work::Work;
    use sync_core::json::Json;
    use sync_core::record::Part;
    use sync_server::ports::product::TypeTable;

    use super::*;

    fn pulled_page(day: &str, registers: &str, saved_at: u64) -> PulledRow {
        let text = format!(
            r#"{{"t":"page","id":"{day}","rc":1000,"ru":{saved_at},"seq":1,"f":{{{registers}}},
                "x":{{"body":{{"merged":false,"rev":1,"text":"Big task"}}}}}}"#
        );
        PulledRow::new(Json::parse(text.as_bytes()).unwrap())
    }

    // What the service's registry says of a page with these registers.
    fn read(registers: &str) -> String {
        let binding = JournalBinding::new().unwrap();
        let row = pulled_page("2026-01-05", registers, 1_000);

        match JournalImport::read_row(binding.registry(), &row) {
            Ok(row) => row.full_form().as_str().to_owned(),
            Err(rule) => rule,
        }
    }

    #[test]
    fn a_page_is_taken_whole_or_refused_by_the_rule_it_breaks_and_never_by_its_value() {
        assert_eq!(
            read(r#""mood":[7,"1000:0:srv"]"#),
            r#"{"f":{"mood":[7,"1000:0:srv"]},"id":"2026-01-05","rc":1000,"ru":1000,"seq":1,"t":"page","x":{"body":{"merged":false,"rev":1,"text":"Big task"}}}"#
        );
        assert_eq!(
            read(r#""documentStamp":["Big task","1000:0:srv"]"#),
            "f.documentStamp is not declared"
        );
        assert_eq!(
            read(r#""weather":["Big task","1000:0:srv"]"#),
            "f.weather is not declared"
        );
        assert_eq!(
            read(r#""mood":[70,"1000:0:srv"]"#),
            "f.mood holds a value outside its rule"
        );
        assert_eq!(read(r#""mood":[7,"noon"]"#), "its f.mood cannot be read");
        assert_eq!(read(""), "it cannot be read as a row");
    }

    // So whatever else a pull brings that the service cannot hold stops the copy, and nothing else is left out of it.
    #[test]
    fn one_field_of_the_cpp_servers_registry_is_not_the_services() {
        let binding = JournalBinding::new().unwrap();
        let old = include_bytes!("../old_server/journal.registry.json");
        let old = Registry::load(&Json::parse(old).unwrap()).unwrap();
        let fields = |registry: &Registry| -> BTreeSet<String> {
            let types = registry.types().iter();
            let fields = types.flat_map(|declared| {
                let fields = declared.fields().iter();
                fields.map(|field| {
                    format!(
                        "{} {}.{}",
                        declared.name(),
                        Part::new(field.kind()).name(),
                        field.name()
                    )
                })
            });
            fields.collect()
        };

        let old_fields = fields(&old);
        let new_fields = fields(binding.registry());

        let changed: Vec<&String> = old_fields.symmetric_difference(&new_fields).collect();
        assert_eq!(changed, ["page f.documentStamp"]);
        assert_eq!(JournalImport::RETIRED, ("page", "documentStamp"));
    }

    // A year of old pages and one of today, claimed one after another for as long as a day gives any.
    #[test]
    fn a_copied_journal_is_owed_newest_first_and_spends_no_more_than_a_day_allows() {
        let binding = JournalBinding::new().unwrap();
        let table = TypeTable::<JournalType>::new("journal", Arc::clone(binding.registry()));
        let codec = PageCodec::new(Arc::new(table.unwrap()));
        let unrated = r#""mood":[null,"1000:0:srv"]"#;
        let scope = ScopeKey::parse("acct:00000000-0000-4000-8000-00000000000a/journal").unwrap();
        let copied_at = EpochMillis::new(1_798_000_000_000);
        let versions =
            PipelineVersions::served(EmbedVersion::new("served"), &SelectionRules::SHIPPED);

        let days = (1..=12).flat_map(|month| (1..=25).map(move |day| (month, day)));
        let old_pages =
            days.map(|(month, day)| (format!("2025-{month:02}-{day:02}"), 1_770_000_000_000));
        let pages = old_pages.chain([("2026-12-23".to_owned(), copied_at.millis() - 3_600_000)]);
        let mut owed: Vec<EchoPage> = pages
            .map(|(day, saved_at)| {
                let row = pulled_page(&day, unrated, saved_at);
                let row = JournalImport::read_row(binding.registry(), &row).unwrap();
                JournalImport::echo_page(&codec, &scope, &row).unwrap().unwrap()
            })
            .collect();
        let john = EchoAccount::first(EchoAccountId::new("00000000-0000-4000-8000-00000000000a"));
        let mut john = john.hear(EchoesAnswer::new(true, EpochMillis::new(1_000))).unwrap();

        let mut claimed: Vec<(Work, String)> = Vec::new();
        for second in 0..1_000 {
            let now = copied_at.plus_millis(second * 1_000);
            let line = vec![DueAccount::new(john.clone(), owed.clone())];
            let Some(claim) = DueAccount::claim_first(line, &versions, now) else {
                continue;
            };
            john = claim.account().clone();
            claimed.push((claim.work(), claim.page().day().text()));

            let page = claim.page().clone();
            let until = page.claimed_until().unwrap();
            let cut = CutFrom::new(
                page.content().body(),
                versions.segment().clone(),
                versions.embed().clone(),
            );
            let page = match claim.work() {
                Work::CutAlone => page.store_cut(until, cut, now).unwrap().release(now),
                Work::Derive => page
                    .store_cut(until, cut, now)
                    .unwrap()
                    .judge(until, true, &versions, now)
                    .unwrap(),
                Work::PlaceAlone => unreachable!("no page was cut by another embedder"),
            };
            owed.retain(|other| other.day() != page.day());
            owed.push(page);
        }

        let runs: Vec<(Work, usize, &str, &str)> = claimed
            .chunk_by(|(work, _), (next, _)| work == next)
            .map(|run| (run[0].0, run.len(), &*run[0].1, &*run[run.len() - 1].1))
            .collect();
        assert_eq!(
            runs,
            [
                (Work::Derive, 1, "2026-12-23", "2026-12-23"),
                (Work::CutAlone, 100, "2025-12-25", "2025-09-01"),
                (Work::Derive, 100, "2025-12-25", "2025-09-01"),
            ]
        );
    }
}
