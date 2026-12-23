use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeKey;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_server::ports::store::{Batch, RowState, ScopeHead, Stored, TableWrite};

use crate::errors::CopyError;
use crate::source::{SourceScope, TypeCounts};
use crate::typed_tables::RebuiltRow;

// Where a record sits in a store: its scope, its type and its id's JCS.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordPlace {
    scope: ScopeKey,
    type_name: Box<str>,
    id: Box<str>,
}

impl RecordPlace {
    pub fn new(scope: &ScopeKey, type_name: &str, id: &str) -> RecordPlace {
        RecordPlace {
            scope: scope.clone(),
            type_name: type_name.into(),
            id: id.into(),
        }
    }
}

// Where a kept revision sits: its record, its text field and the rev it was superseded at.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RevisionPlace {
    record: RecordPlace,
    field: Box<str>,
    rev: u64,
}

impl RevisionPlace {
    pub fn new(record: RecordPlace, field: &str, rev: u64) -> RevisionPlace {
        RevisionPlace {
            record,
            field: field.into(),
            rev,
        }
    }
}

// The engine's part as the copy's transaction reads it back, held to the source alone, never to the map.
pub struct WrittenStore {
    registry: Arc<Registry>,
    heads: BTreeMap<ScopeKey, ScopeHead>,
    records: BTreeMap<RecordPlace, (RowState, Canonical)>,
    revisions: BTreeMap<RevisionPlace, Box<str>>,
    counts: BTreeMap<ScopeKey, BTreeMap<Box<str>, TypeCounts>>,
}

impl WrittenStore {
    pub fn new(registry: &Arc<Registry>, written: &Batch) -> Result<WrittenStore, CopyError> {
        let mut records = BTreeMap::new();
        let mut counts: BTreeMap<ScopeKey, BTreeMap<Box<str>, TypeCounts>> = BTreeMap::new();
        for (address, write) in written.rows() {
            let stored_row = write.stored_row();
            let type_name = registry.type_decl_by_id(address.key().type_id()).name();
            let form = match stored_row.stored()? {
                Stored::Row(row) => row.full_form(),
                Stored::Spent(spent) => spent.thin_form(),
            };
            let place = RecordPlace::new(
                address.scope(),
                type_name,
                address.key().id().canonical().as_str(),
            );
            records.insert(place, (stored_row.state().clone(), form));

            let counted = counts.entry(address.scope().clone()).or_default();
            let counted = counted.entry(type_name.into()).or_default();
            *counted = match stored_row.state() {
                RowState::Present { .. } => counted.with_alive(1),
                RowState::Dead { .. } => counted.with_dead(1),
                RowState::Spent => counted.with_spent(1),
            };
        }

        let mut revisions = BTreeMap::new();
        for (key, write) in written.revisions() {
            let revision = match write {
                TableWrite::Put(revision) => revision,
                TableWrite::Delete => {
                    unreachable!("a store read back holds no revision it deletes")
                }
            };
            let row = key.field().row();
            let type_decl = registry.type_decl_by_id(row.key().type_id());
            let Some(field) = type_decl.field_by_id(key.field().field()) else {
                unreachable!("a stored revision's field is one its type declares");
            };
            let record = RecordPlace::new(
                row.scope(),
                type_decl.name(),
                row.key().id().canonical().as_str(),
            );
            let place = RevisionPlace::new(record, field.name(), key.rev().get());
            revisions.insert(place, revision.text().into());

            let counted = counts.entry(row.scope().clone()).or_default();
            let counted = counted.entry(type_decl.name().into()).or_default();
            *counted = counted.with_revisions(1);
        }

        Ok(WrittenStore {
            registry: Arc::clone(registry),
            heads: written.scopes().clone(),
            records,
            revisions,
            counts,
        })
    }

    // Holds every scope as written to the one the C++ server held, and holds no other.
    pub fn check_scopes(&self, scopes: &[SourceScope]) -> Result<(), CopyError> {
        for scope in scopes {
            self.check_scope(scope)?;
        }

        let read: Vec<&ScopeKey> = scopes.iter().map(SourceScope::key).collect();
        if let Some(other) = self.heads.keys().find(|key| !read.contains(key)) {
            return Err(CopyError::HeadOtherwise {
                scope: other.clone(),
                field: "key",
            });
        }

        Ok(())
    }

    // Holds one scope to the C++ server's: counts, rows less retired fields, revisions and the head's columns.
    pub fn check_scope(&self, scope: &SourceScope) -> Result<(), CopyError> {
        let key = scope.key();

        let no_counts = BTreeMap::new();
        let written_counts = self.counts.get(key).unwrap_or(&no_counts);
        let read_counts = scope.counts();
        let type_names = written_counts.keys().chain(read_counts.keys());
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
                        scope: key.clone(),
                        type_name: type_name.clone(),
                        entries,
                        read,
                        written,
                    });
                }
            }
        }

        for row in scope.rows().iter().chain(scope.spent()) {
            self.check_row(key, row)?;
        }

        for revision in scope.revisions() {
            let record = RecordPlace::new(key, revision.type_name(), revision.id().as_str());
            let place = RevisionPlace::new(record, revision.field(), revision.rev().get());
            if self.revisions.get(&place).map(|text| &**text) != Some(revision.text()) {
                return Err(CopyError::WrittenOtherwise {
                    scope: key.clone(),
                    type_name: revision.type_name().into(),
                    id: revision.id().as_str().into(),
                    field: format!("{} at rev {}", revision.field(), revision.rev().get()).into(),
                });
            }
        }

        self.check_head(scope)
    }

    // Holds one row to its rebuilt C++ row less retired fields, naming the first member that differs.
    pub fn check_row(&self, scope: &ScopeKey, row: &RebuiltRow) -> Result<(), CopyError> {
        let otherwise = |field: &str| CopyError::WrittenOtherwise {
            scope: scope.clone(),
            type_name: row.type_name().into(),
            id: row.id().as_str().into(),
            field: field.into(),
        };

        let place = RecordPlace::new(scope, row.type_name(), row.id().as_str());
        let Some((_, written)) = self.records.get(&place) else {
            return Err(otherwise("id"));
        };
        let retired = self.registry.type_decl(row.type_name()).map(|type_decl| type_decl.retired());
        let expected = row.without_fields(retired.unwrap_or_default());
        if Canonical::new(&expected) == *written {
            return Ok(());
        }

        let Ok(written) = Json::parse(written.as_str().as_bytes()) else {
            return Err(otherwise("row"));
        };
        let names = ["t", "id", "seq", "rc", "ru", "born", "life", "f", "x", "v"];
        for name in names {
            let (Some(Json::Object(expected)), Some(Json::Object(written))) =
                (expected.get(name), written.get(name))
            else {
                if expected.get(name) != written.get(name) {
                    return Err(otherwise(name));
                }
                continue;
            };
            let fields = expected.members().iter().chain(written.members()).map(|(field, _)| field);
            for field in fields {
                if expected.get(field) != written.get(field) {
                    return Err(otherwise(&format!("{name}.{field}")));
                }
            }
        }

        Err(otherwise("row"))
    }

    // Holds the head as written to the C++ server's columns: seq, state and death, owner, digest, counters and open.
    pub fn check_head(&self, scope: &SourceScope) -> Result<(), CopyError> {
        let otherwise = |field: &'static str| CopyError::HeadOtherwise {
            scope: scope.key().clone(),
            field,
        };

        let Some(head) = self.heads.get(scope.key()) else {
            return Err(otherwise("key"));
        };
        let written_counters: BTreeMap<&str, u64> = head
            .counters()
            .iter()
            .filter(|(_, alive)| **alive > 0)
            .map(|(type_id, alive)| (self.registry.type_decl_by_id(*type_id).name(), *alive))
            .collect();
        let read_counters: BTreeMap<&str, u64> = scope
            .counters()
            .iter()
            .filter(|(_, alive)| **alive > 0)
            .map(|(type_name, alive)| (&**type_name, *alive))
            .collect();

        let fields = [
            ("seq", head.seq() == scope.seq()),
            ("state", head.state() == scope.state()),
            ("owner", head.owner() == scope.owner()),
            ("digest", head.digest() == scope.digest()),
            ("counters", written_counters == read_counters),
            ("open", head.open() == scope.open()),
        ];
        match fields.into_iter().find(|(_, equal)| !equal) {
            Some((field, _)) => Err(otherwise(field)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use binding::binding::RoadmapBinding;
    use sync_core::clock::EpochMs;
    use sync_core::digest::Digest;
    use sync_core::id::{AccountId, RecordId, RecordKey, TreeId};
    use sync_core::json::Object;
    use sync_core::row::Row;
    use sync_core::seq::Seq;
    use sync_postgres::scope_sums::ScopeSums;
    use sync_postgres::scopes::ScopeColumns;
    use sync_server::ports::store::{
        Revision, RevisionKey, RowAddress, RowWrite, ScopeState, TextField,
    };

    use super::*;
    use crate::source::SourceRevision;

    // A tree's scope as the C++ server held it, its digest summed from the rows given, which are rebuilt C++ rows.
    fn held_scope(
        state: ScopeState,
        counters: &[(&str, u64)],
        open: bool,
        rows: &[&str],
    ) -> SourceScope {
        let rows: Vec<RebuiltRow> =
            rows.iter().map(|row| RebuiltRow::new(Json::parse(row.as_bytes()).unwrap())).collect();
        let digest = rows.iter().filter_map(RebuiltRow::hash).fold(Digest::ZERO, Digest::add_hash);
        let counters =
            counters.iter().map(|(type_name, alive)| ((*type_name).into(), *alive)).collect();

        let mut scope = SourceScope::new(
            ScopeKey::parse("tree:t_00000000000000a1").unwrap(),
            AccountId::new("00000000-0000-4000-8000-00000000000a").unwrap(),
            state,
            Seq::new(7).unwrap(),
            counters,
            digest,
            open,
        );
        for row in rows {
            scope.add_row(row);
        }
        scope
    }

    // The store as the import writes a scope: rows decoded, spent ids thin, revisions kept, the head summed.
    fn written_store(scope: &SourceScope) -> WrittenStore {
        let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
        let mut batch = Batch::new();
        let mut sums = ScopeSums::new(&registry);
        for rebuilt in scope.rows() {
            let row = Row::decode(&registry, rebuilt.json()).unwrap();
            sums.add(row.record(), row.page_form().hash());
            batch.put_row(RowWrite::new(scope.key().clone(), &row));
        }

        for spent in scope.spent() {
            let type_decl = registry.type_decl(spent.type_name()).unwrap();
            let id = RecordId::new(spent.json().get("id").unwrap()).unwrap();
            let seq =
                spent.json().get("seq").and_then(Json::as_number).unwrap().safe_count().unwrap();
            let thin = Canonical::new(spent.json());
            let write = RowWrite::spent(
                scope.key().clone(),
                Arc::clone(type_decl),
                id,
                Seq::new(seq).unwrap(),
                thin,
            );
            batch.put_row(write);
        }

        for revision in scope.revisions() {
            let type_decl = registry.type_decl(revision.type_name()).unwrap();
            let id = Json::parse(revision.id().as_str().as_bytes()).unwrap();
            let key = RecordKey::new(type_decl.id(), RecordId::new(&id).unwrap());
            let row = RowAddress::new(scope.key().clone(), key);
            let field = TextField::new(row, type_decl.field(revision.field()).unwrap().id());
            let key = RevisionKey::new(field, revision.rev());
            let archived_at = EpochMs::new(5000).unwrap();
            batch.keep_revision(Revision::new(
                key,
                revision.text(),
                Object::default(),
                archived_at,
            ));
        }

        let tree = TreeId::new("t_00000000000000a1").unwrap();
        let head = ScopeColumns::governed_tree(&registry, tree, scope.owner().clone()).unwrap();
        let head = sums.summed_head(head.with_state(scope.state()).with_seq(scope.seq()));
        batch.put_scope(head);

        WrittenStore::new(&registry, &batch).unwrap()
    }

    // Past the counts, each row alive or dead, each spent id and each revision written otherwise is named by its place.
    #[test]
    fn a_record_written_otherwise_is_named_by_its_place() {
        let bowline = r#"{"born":"1000:0:srv","f":{"label":["Tie a bowline","2000:0:srv"]},"id":"tie-a-bowline",
            "life":["alive","1000:0:srv"],"rc":1000,"ru":2000,"seq":3,"t":"node"}"#;
        let relabelled_bowline = r#"{"born":"1000:0:srv","f":{"label":["Tie a reef knot","2000:0:srv"]},
            "id":"tie-a-bowline","life":["alive","1000:0:srv"],"rc":1000,"ru":2000,"seq":3,"t":"node"}"#;
        let cleat = r#"{"born":"1000:0:srv","f":{"label":["Tie a cleat hitch","1000:0:srv"]},"id":"tie-a-cleat-hitch",
            "life":["dead","3000:0:srv"],"rc":1000,"ru":3000,"seq":4,"t":"node"}"#;
        let relabelled_cleat = r#"{"born":"1000:0:srv","f":{"label":["Tie a clove hitch","1000:0:srv"]},
            "id":"tie-a-cleat-hitch","life":["dead","3000:0:srv"],"rc":1000,"ru":3000,"seq":4,"t":"node"}"#;
        let spent_task =
            r#"{"id":"s_0000000000000001","life":["dead","4000:0:srv"],"seq":5,"t":"subtask"}"#;
        let restamped_task =
            r#"{"id":"s_0000000000000001","life":["dead","4100:0:srv"],"seq":5,"t":"subtask"}"#;
        let held = |rows: &[&str], spent: &str, note: &str| {
            let mut scope = held_scope(ScopeState::Alive, &[("node", 1)], false, rows);
            scope.add_spent(RebuiltRow::new(Json::parse(spent.as_bytes()).unwrap()));
            let step = Canonical::new(&Json::String("tie-a-bowline".into()));
            let revision =
                SourceRevision::new("stepNote", step, "text", Seq::new(5).unwrap(), note);
            scope.add_revision(revision);
            scope
        };
        let written = written_store(&held(&[bowline, cleat], spent_task, "Big note"));

        let checked: Vec<String> = [
            held(&[relabelled_bowline, cleat], spent_task, "Big note"),
            held(&[bowline, relabelled_cleat], spent_task, "Big note"),
            held(&[bowline, cleat], restamped_task, "Big note"),
            held(&[bowline, cleat], spent_task, "Small note"),
            held(&[bowline], spent_task, "Big note"),
        ]
        .iter()
        .map(|scope| written.check_scope(scope).unwrap_err().to_string())
        .collect();

        written.check_scope(&held(&[bowline, cleat], spent_task, "Big note")).unwrap();
        assert_eq!(
            checked,
            [
                "tree:t_00000000000000a1 node \"tie-a-bowline\" was written with another f.label than the source held",
                "tree:t_00000000000000a1 node \"tie-a-cleat-hitch\" was written with another f.label than the source held",
                "tree:t_00000000000000a1 subtask \"s_0000000000000001\" was written with another life than the source held",
                "tree:t_00000000000000a1 stepNote \"tie-a-bowline\" was written with another text at rev 5 than the source held",
                "tree:t_00000000000000a1 holds 1 node dead rows written, where the source held 0",
            ]
        );
    }

    // The head is held to the C++ server's own columns, never to what the copy summed: each one apart is named.
    #[test]
    fn a_head_is_held_to_the_columns_the_cpp_server_stored() {
        let bowline = r#"{"born":"1000:0:srv","f":{"label":["Tie a bowline","2000:0:srv"]},"id":"tie-a-bowline",
            "life":["alive","1000:0:srv"],"rc":1000,"ru":2000,"seq":3,"t":"node"}"#;
        let died = ScopeState::Dead {
            at: EpochMs::new(5_000).unwrap(),
        };
        let written = written_store(&held_scope(died, &[("node", 1)], false, &[bowline]));

        let mut other_digest = held_scope(died, &[("node", 1)], false, &[]);
        other_digest.add_row(RebuiltRow::new(Json::parse(bowline.as_bytes()).unwrap()));
        let checked: Vec<String> = [
            held_scope(
                ScopeState::Dead {
                    at: EpochMs::new(5_060).unwrap(),
                },
                &[("node", 1)],
                false,
                &[bowline],
            ),
            held_scope(died, &[("node", 2)], false, &[bowline]),
            held_scope(died, &[("node", 1)], true, &[bowline]),
            other_digest,
        ]
        .iter()
        .map(|scope| written.check_scope(scope).unwrap_err().to_string())
        .collect();

        written
            .check_scope(&held_scope(
                died,
                &[("node", 1), ("edge", 0)],
                false,
                &[bowline],
            ))
            .unwrap();
        assert_eq!(
            checked,
            [
                "tree:t_00000000000000a1's head was written with another state than the source held",
                "tree:t_00000000000000a1's head was written with another counters than the source held",
                "tree:t_00000000000000a1's head was written with another open than the source held",
                "tree:t_00000000000000a1's head was written with another digest than the source held",
            ]
        );
    }
}
