use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_server::ports::store::{Batch, RowState, ScopeHead, Stored, TableWrite};

use crate::errors::CopyError;
use crate::rails::RailsMap;
use crate::source::{SourceScope, TypeCounts};

// The target as the copy's own transaction reads it back before it commits: every head, row and kept revision.
pub struct WrittenStore {
    heads: BTreeMap<String, ScopeHead>,
    records: BTreeMap<(String, String, String), (RowState, Canonical)>,
    revisions: BTreeMap<(String, String, String, String, u64), Box<str>>,
}

impl WrittenStore {
    pub fn new(registry: &Registry, written: &Batch) -> Result<WrittenStore, CopyError> {
        let heads =
            written.scopes().iter().map(|(key, head)| (key.as_str().to_owned(), head.clone()));

        let mut records = BTreeMap::new();
        for (address, write) in written.rows() {
            let stored_row = write.stored_row();
            let type_name = registry.type_decl_by_id(address.key().type_id()).name().to_owned();
            let form = match stored_row.stored()? {
                Stored::Row(row) => row.full_form(),
                Stored::Spent(spent) => spent.thin_form(),
            };
            let key = (
                address.scope().as_str().to_owned(),
                type_name,
                address.key().id().canonical().as_str().to_owned(),
            );
            records.insert(key, (stored_row.state().clone(), form));
        }

        let mut revisions = BTreeMap::new();
        for (key, write) in written.revisions() {
            let TableWrite::Put(revision) = write else {
                continue;
            };
            let row = key.field().row();
            let type_decl = registry.type_decl_by_id(row.key().type_id());
            let field = type_decl.field_by_id(key.field().field()).map_or("", |field| field.name());
            let place = (
                row.scope().as_str().to_owned(),
                type_decl.name().to_owned(),
                row.key().id().canonical().as_str().to_owned(),
                field.to_owned(),
                key.rev().get(),
            );
            revisions.insert(place, revision.text().into());
        }

        Ok(WrittenStore {
            heads: heads.collect(),
            records,
            revisions,
        })
    }

    // How many alive and dead rows, spent ids and revisions of each type each scope holds as written.
    pub fn counts(&self) -> BTreeMap<String, BTreeMap<String, TypeCounts>> {
        let mut counts: BTreeMap<String, BTreeMap<String, TypeCounts>> = BTreeMap::new();
        for ((scope, type_name, _), (state, _)) in &self.records {
            let counted =
                counts.entry(scope.clone()).or_default().entry(type_name.clone()).or_default();
            *counted = match state {
                RowState::Present { .. } => counted.with_alive(1),
                RowState::Dead { .. } => counted.with_dead(1),
                RowState::Spent => counted.with_spent(1),
            };
        }
        for (scope, type_name, _, _, _) in self.revisions.keys() {
            let counted =
                counts.entry(scope.clone()).or_default().entry(type_name.clone()).or_default();
            *counted = counted.with_revisions(1);
        }

        counts
    }

    // Holds the scope as written to what the source held: each count by type, each row and spent id field by field
    // as the rails registry takes it, each kept revision, and the head's seq and death beside what its rows come to.
    pub fn check_scope(
        &self,
        rails: &RailsMap,
        scope: &SourceScope,
        mapped: &ScopeHead,
    ) -> Result<(), CopyError> {
        let key = scope.key().as_str();

        let written_counts = self.counts().remove(key).unwrap_or_default();
        let read_counts = scope.counts();
        let type_names =
            written_counts.keys().map(String::as_str).chain(read_counts.keys().map(|name| &**name));
        for type_name in type_names {
            let read = read_counts.get(type_name).copied().unwrap_or_default();
            let written = written_counts.get(type_name).copied().unwrap_or_default();
            let tallies = [
                ("alive rows", read.alive(), written.alive()),
                ("dead rows", read.dead(), written.dead()),
                ("spent ids", read.spent(), written.spent()),
                ("revisions", read.revisions(), written.revisions()),
            ];
            for (entries, read, written) in tallies {
                if read != written {
                    return Err(CopyError::CountOther {
                        scope: scope.key().clone(),
                        type_name: type_name.into(),
                        entries,
                        read,
                        written,
                    });
                }
            }
        }

        for row in scope.rows().iter().chain(scope.spent()) {
            let otherwise = |field: &str| CopyError::WrittenOtherwise {
                scope: scope.key().clone(),
                type_name: row.type_name().into(),
                id: row.id().as_str().into(),
                field: field.into(),
            };

            let place = (
                key.to_owned(),
                row.type_name().to_owned(),
                row.id().as_str().to_owned(),
            );
            let Some((_, written)) = self.records.get(&place) else {
                return Err(otherwise("id"));
            };
            let Some(taken) = rails.taken_row(row) else {
                return Err(otherwise("t"));
            };
            if Canonical::new(&taken) == *written {
                continue;
            }

            let Ok(written) = Json::parse(written.as_str().as_bytes()) else {
                return Err(otherwise("row"));
            };
            let names = ["t", "id", "seq", "rc", "ru", "born", "life", "f", "x", "v"];
            for name in names {
                let (Some(Json::Object(taken)), Some(Json::Object(written))) =
                    (taken.get(name), written.get(name))
                else {
                    if taken.get(name) != written.get(name) {
                        return Err(otherwise(name));
                    }
                    continue;
                };
                let fields =
                    taken.members().iter().chain(written.members()).map(|(field, _)| field);
                for field in fields {
                    if taken.get(field) != written.get(field) {
                        return Err(otherwise(&format!("{name}.{field}")));
                    }
                }
            }
            return Err(otherwise("row"));
        }

        for revision in scope.revisions() {
            let place = (
                key.to_owned(),
                revision.type_name().to_owned(),
                revision.id().as_str().to_owned(),
                revision.field().to_owned(),
                revision.rev().get(),
            );
            if self.revisions.get(&place).map(|text| &**text) != Some(revision.text()) {
                return Err(CopyError::WrittenOtherwise {
                    scope: scope.key().clone(),
                    type_name: revision.type_name().into(),
                    id: revision.id().as_str().into(),
                    field: format!("{} at rev {}", revision.field(), revision.rev().get()).into(),
                });
            }
        }

        let otherwise = |field: &'static str| CopyError::HeadOtherwise {
            scope: scope.key().clone(),
            field,
        };
        let Some(head) = self.heads.get(key) else {
            return Err(otherwise("key"));
        };
        let fields = [
            ("seq", head.seq() == scope.seq()),
            ("state", head.state() == scope.state()),
            ("owner", head.owner() == scope.owner()),
            ("digest", head.digest() == mapped.digest()),
            ("counters", head.counters() == mapped.counters()),
            ("open", head.open() == mapped.open()),
            ("clock", head.clock_ms() == mapped.clock_ms()),
        ];
        match fields.into_iter().find(|(_, equal)| !equal) {
            Some((field, _)) => Err(otherwise(field)),
            None => Ok(()),
        }
    }
}
