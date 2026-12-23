use std::io;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ScopeKey, ScopePlace};
use sync_core::row::Row;
use sync_postgres::import::form::{HeldCounts, ImportEntry, ImportWriter, ImportedScope};
use sync_postgres::scope_sums::ScopeSums;
use sync_server::ports::store::{ScopeHead, Stored};

use crate::errors::{CopyError, Finding};
use crate::pulls::{PulledRow, PulledScope, PulledScopes};
use crate::source::SourceGym;

// Proven pulls as the service's registry reads them, which declares every field the C++ server's did: none is dropped.
pub struct GymImport<'r> {
    registry: &'r Registry,
    entries: Vec<ImportEntry>,
}

impl<'r> GymImport<'r> {
    // Each account, then each scope's head and records, in the import's order; or every record the registry refuses.
    pub fn new(
        registry: &'r Registry,
        source: &SourceGym,
        pulled: &PulledScopes,
    ) -> Result<GymImport<'r>, CopyError> {
        let accounts = source.scopes().values().map(|scope| scope.account().clone());
        let mut entries: Vec<ImportEntry> = accounts.map(ImportEntry::Account).collect();

        let mut findings = Vec::new();
        for (key, scope) in pulled.scopes() {
            let mut records = Vec::new();
            for (name, row) in scope.rows() {
                match GymImport::read_row(registry, row) {
                    Ok(record) => records.push(record),
                    Err(rule) => {
                        findings.push(Finding::record(key, name.type_name(), name.id(), &rule));
                    }
                }
            }

            let head = GymImport::scope_head(registry, key, scope, &records);
            entries.push(ImportEntry::Scope(head));
            entries.extend(records.into_iter().map(ImportEntry::Record));
        }

        if !findings.is_empty() {
            return Err(CopyError::Unmapped(findings));
        }
        Ok(GymImport { registry, entries })
    }

    // The row or spent id as the registry reads it, or the rule it breaks: named here, since an import quotes the value.
    pub fn read_row(registry: &Registry, row: &PulledRow) -> Result<Stored, String> {
        if !row.is_alive() {
            let spent = ImportEntry::decode_spent(registry, row.json());
            return spent.map(Stored::Spent).map_err(|_| "is no spent id".to_owned());
        }

        let read = Row::decode(registry, row.json())
            .map_err(|error| format!("its {} cannot be read", error.place()))?;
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

        Ok(Stored::Row(read))
    }

    // The head at the seq pulled, the rest of it summed from the records: its digest, its counters, `open` and its clock.
    pub fn scope_head(
        registry: &Registry,
        key: &ScopeKey,
        scope: &PulledScope,
        records: &[Stored],
    ) -> ImportedScope {
        let ScopePlace::Product { account, product } = key.place() else {
            unreachable!("a pulled scope is a product's, as it is the source's");
        };
        let mut sums = ScopeSums::new(registry);
        for record in records {
            let hash = record.alive_row().and_then(|row| row.page_form().hash());
            sums.add(record.record(), hash);
        }
        let head = ScopeHead::product(account, product).with_seq(scope.seq());

        let alive = scope.rows().values().filter(|row| row.is_alive()).count();
        let held = HeldCounts::new()
            .with_rows(alive as u64)
            .with_spent((scope.rows().len() - alive) as u64);
        ImportedScope::new(sums.summed_head(head), held)
    }

    pub fn text(&self) -> io::Result<Vec<u8>> {
        let mut writer = ImportWriter::new(Vec::new(), self.registry);
        for entry in &self.entries {
            writer.write(entry)?;
        }
        writer.finish()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use binding::binding::GymBinding;
    use sync_core::json::Json;

    use super::*;

    // What the service's registry says of a weigh-in, its register `kg` written as given.
    fn weigh_in(registers: &str) -> String {
        let binding = GymBinding::new().unwrap();
        let text = format!(
            r#"{{"t":"weighin","id":"2026-01-05","life":["alive","1000:0:r_johndoephone"],"rc":1000,"ru":1000,"seq":1,
                "f":{{"recordedAt":[1000,"1000:0:r_johndoephone"],{registers}}}}}"#
        );
        let row = PulledRow::new(Json::parse(text.as_bytes()).unwrap());

        match GymImport::read_row(binding.registry(), &row) {
            Ok(record) => record.alive_row().unwrap().full_form().as_str().to_owned(),
            Err(rule) => rule,
        }
    }

    #[test]
    fn a_row_is_taken_whole_or_refused_by_the_rule_it_breaks_and_never_by_its_value() {
        assert_eq!(
            weigh_in(r#""kg":[82.5,"1000:0:r_johndoephone"]"#),
            r#"{"f":{"kg":[82.5,"1000:0:r_johndoephone"],"recordedAt":[1000,"1000:0:r_johndoephone"]},"id":"2026-01-05","life":["alive","1000:0:r_johndoephone"],"rc":1000,"ru":1000,"seq":1,"t":"weighin"}"#
        );
        assert_eq!(
            weigh_in(r#""kg":[82.5,"1000:0:r_johndoephone"],"mood":["fine","1000:0:srv"]"#),
            "f.mood is not declared"
        );
        assert_eq!(
            weigh_in(r#""kg":[825,"1000:0:r_johndoephone"]"#),
            "f.kg holds a value outside its rule"
        );
        assert_eq!(weigh_in(r#""kg":[82.5,"noon"]"#), "its f.kg cannot be read");
    }

    // Every type and field of the C++ server's registry which the service's lacks, or keeps in another part of a row.
    #[test]
    fn the_service_declares_every_field_the_cpp_server_kept() {
        let binding = GymBinding::new().unwrap();
        let old = include_bytes!("../old_server/gym.registry.json");
        let old = Registry::load(&Json::parse(old).unwrap()).unwrap();
        let fields = |registry: &Registry| -> BTreeSet<String> {
            let types = registry.types().iter();
            let fields = types.flat_map(|declared| {
                let fields = declared.fields().iter();
                fields.map(|field| {
                    let part = sync_core::record::Part::new(field.kind());
                    format!("{} {}.{}", declared.name(), part.name(), field.name())
                })
            });
            fields.collect()
        };

        let old_fields = fields(&old);
        let new_fields = fields(binding.registry());

        assert_eq!(old_fields, new_fields);
    }
}
