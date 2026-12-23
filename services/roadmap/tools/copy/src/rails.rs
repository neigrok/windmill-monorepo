use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{ScopeKey, ScopePlace};
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::row::Row;
use sync_postgres::import::form::{
    HeldCounts, ImportEntry, ImportWriter, ImportedRevision, ImportedScope,
};
use sync_postgres::scope_sums::ScopeSums;
use sync_postgres::scopes::ScopeColumns;
use sync_server::ports::store::{ScopeHead, Stored};

use crate::errors::CopyError;
use crate::source::{SourceScope, SourceSnapshot};
use crate::typed_tables::RebuiltRow;

// The rails registry the C++ rows are mapped into: fields it retires dropped, any other undeclared one refused.
pub struct RailsMap {
    registry: Arc<Registry>,
    copied_at: EpochMs,
}

impl RailsMap {
    pub fn new(registry: Arc<Registry>, copied_at: EpochMs) -> RailsMap {
        RailsMap {
            registry,
            copied_at,
        }
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    // The row as the rails registry takes it; refused, naming the place, for a field neither declared nor retired.
    pub fn taken_row(&self, scope: &ScopeKey, row: &RebuiltRow) -> Result<Json, CopyError> {
        let unmapped = |place: &str| CopyError::Unmapped {
            scope: scope.clone(),
            type_name: row.type_name().into(),
            id: row.id().as_str().into(),
            place: place.into(),
        };

        let Some(type_decl) = self.registry.type_decl(row.type_name()) else {
            return Err(unmapped("t"));
        };
        let Json::Object(members) = row.json() else {
            return Err(unmapped("row"));
        };

        let mut taken = BTreeMap::new();
        for (name, value) in members.members() {
            let ("f" | "x" | "v", Json::Object(fields)) = (&**name, value) else {
                taken.insert(name.clone(), value.clone());
                continue;
            };

            let mut kept = BTreeMap::new();
            for (field, field_value) in fields.members() {
                if type_decl.field(field).is_some() {
                    kept.insert(field.clone(), field_value.clone());
                    continue;
                }
                if !type_decl.retired().contains(field) {
                    return Err(unmapped(&format!("{name}.{field}")));
                }
            }
            if !kept.is_empty() {
                taken.insert(name.clone(), Json::Object(Object::new(kept)));
            }
        }

        Ok(Json::Object(Object::new(taken)))
    }

    // The import a snapshot comes to: owners, then each scope's head, records and revisions in the import's order.
    pub fn import(&self, snapshot: &SourceSnapshot) -> Result<RailsImport, CopyError> {
        let mut entries: Vec<ImportEntry> =
            snapshot.owners().iter().cloned().map(ImportEntry::Account).collect();

        let owners: BTreeSet<_> = snapshot.owners().iter().map(|owner| owner.id()).collect();
        let scope_keys: BTreeSet<&ScopeKey> =
            snapshot.scopes().iter().map(SourceScope::key).collect();
        for scope in snapshot.scopes() {
            if !owners.contains(scope.owner()) {
                let owner = scope.owner().clone();
                return Err(CopyError::NoOwner {
                    scope: scope.key().clone(),
                    owner,
                });
            }
            if let ScopePlace::Overlay { tree, .. } = scope.key().place()
                && !scope_keys.contains(&ScopeKey::tree(&tree))
            {
                let overlay = scope.key().clone();
                return Err(CopyError::OverlayWithoutTree { overlay });
            }

            entries.extend(self.scope_entries(scope)?);
        }

        Ok(RailsImport { entries })
    }

    // One scope's head, then its rows and spent ids by type and id, each row's revisions after it.
    pub fn scope_entries(&self, scope: &SourceScope) -> Result<Vec<ImportEntry>, CopyError> {
        let records = self.scope_records(scope)?;
        let head = self.imported_head(scope, &records)?;

        let mut entries = vec![ImportEntry::Scope(head)];
        for record in records {
            let revisions = self.record_revisions(scope, &record)?;
            entries.push(ImportEntry::Record(record));
            entries.extend(revisions);
        }

        Ok(entries)
    }

    // The scope's rows and spent ids as the rails registry decodes them, in the import's order.
    pub fn scope_records(&self, scope: &SourceScope) -> Result<Vec<Stored>, CopyError> {
        let unmapped = |row: &RebuiltRow, place: &str| CopyError::Unmapped {
            scope: scope.key().clone(),
            type_name: row.type_name().into(),
            id: row.id().as_str().into(),
            place: place.into(),
        };

        let mut records = Vec::new();
        for row in scope.rows() {
            let taken = self.taken_row(scope.key(), row)?;
            let decoded = Row::decode(&self.registry, &taken)
                .map_err(|error| unmapped(row, error.place()))?;
            records.push(Stored::Row(decoded));
        }
        for spent in scope.spent() {
            let taken = self.taken_row(scope.key(), spent)?;
            let decoded = ImportEntry::decode_spent(&self.registry, &taken)
                .map_err(|error| unmapped(spent, &error.to_string()))?;
            records.push(Stored::Spent(decoded));
        }

        records.sort_by(|a, b| {
            let a_key = (a.record().type_decl().name(), a.id().canonical().as_str());
            let b_key = (b.record().type_decl().name(), b.id().canonical().as_str());
            a_key.cmp(&b_key)
        });
        Ok(records)
    }

    // The scope's head summed again from its records, beside what the import is told it holds.
    pub fn imported_head(
        &self,
        scope: &SourceScope,
        records: &[Stored],
    ) -> Result<ImportedScope, CopyError> {
        let mut sums = ScopeSums::new(&self.registry);
        for record in records {
            let hash = record.alive_row().and_then(|row| row.page_form().hash());
            sums.add(record.record(), hash);
        }

        let head = match scope.key().place() {
            ScopePlace::Product { account, product } => ScopeHead::product(account, product),
            ScopePlace::Overlay { account, tree } => ScopeHead::overlay(account, tree),
            ScopePlace::Tree(tree) => {
                ScopeColumns::governed_tree(&self.registry, tree, scope.owner().clone()).map_err(
                    |fault| CopyError::HeadUnplaced {
                        scope: scope.key().clone(),
                        cause: fault.to_string(),
                    },
                )?
            }
        };
        let head = sums.summed_head(head.with_state(scope.state()).with_seq(scope.seq()));

        let spent_count =
            records.iter().filter(|record| matches!(record, Stored::Spent(_))).count();
        let held = HeldCounts::new()
            .with_rows((records.len() - spent_count) as u64)
            .with_spent(spent_count as u64)
            .with_revisions(scope.revisions().len() as u64);
        Ok(ImportedScope::new(head, held))
    }

    // The kept revisions of one record, by field and rev, each dated by the copy: C++ kept no time of a replaced text.
    pub fn record_revisions(
        &self,
        scope: &SourceScope,
        record: &Stored,
    ) -> Result<Vec<ImportEntry>, CopyError> {
        let id = record.id().canonical().as_str();
        let type_name = record.record().type_decl().name();

        let mut kept: Vec<_> = scope
            .revisions()
            .iter()
            .filter(|revision| revision.type_name() == type_name && revision.id().as_str() == id)
            .collect();
        kept.sort_by(|a, b| (a.field(), a.rev()).cmp(&(b.field(), b.rev())));

        let mut entries = Vec::new();
        for revision in kept {
            let revision = BTreeMap::from([
                ("archive".into(), Json::Object(Object::default())),
                (
                    "archivedAt".into(),
                    Json::Number(Number::count(self.copied_at.get())),
                ),
                ("field".into(), Json::String(revision.field().into())),
                (
                    "rev".into(),
                    Json::Number(Number::count(revision.rev().get())),
                ),
                ("text".into(), Json::String(revision.text().into())),
            ]);
            let decoded = ImportedRevision::decode(&Json::Object(Object::new(revision))).map_err(
                |error| CopyError::Unmapped {
                    scope: scope.key().clone(),
                    type_name: type_name.into(),
                    id: id.into(),
                    place: error.to_string().into(),
                },
            )?;
            entries.push(ImportEntry::Revision(decoded));
        }
        Ok(entries)
    }
}

// What a copy imports: the owners, and every scope with its records and revisions, in the import's order.
pub struct RailsImport {
    entries: Vec<ImportEntry>,
}

impl RailsImport {
    pub fn entries(&self) -> &[ImportEntry] {
        &self.entries
    }

    // The heads it imports, by key.
    pub fn heads(&self) -> BTreeMap<&ScopeKey, &ScopeHead> {
        let scopes = self.entries.iter().filter_map(|entry| match entry {
            ImportEntry::Scope(scope) => Some(scope.head()),
            ImportEntry::Account(_)
            | ImportEntry::Record(_)
            | ImportEntry::Revision(_)
            | ImportEntry::End(_) => None,
        });
        scopes.map(|head| (head.key(), head)).collect()
    }

    // The import's text, every entry on a line under its hash and the totals last.
    pub fn text(&self, registry: &Registry) -> io::Result<Vec<u8>> {
        let mut writer = ImportWriter::new(Vec::new(), registry);
        for entry in &self.entries {
            writer.write(entry)?;
        }
        writer.finish()
    }
}
