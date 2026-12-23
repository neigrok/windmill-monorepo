use std::collections::HashSet;
use std::sync::Arc;

use sync_core::clock::{EpochMs, SkewBound};
use sync_core::declarations::fields::{FieldDecl, FieldKind};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::ScopeKind;
use sync_core::id::{RecordKey, ScopeKey, TypeId};
use sync_core::record::Record;
use sync_core::seq::Seq;
use sync_core::text::tokens::Token;
use sync_server::ports::store::{
    Revision, RevisionKey, RowAddress, ScopeHead, Stored, StoredRow, TextField,
};

use crate::import::errors::{ImportFault, ImportRule};
use crate::import::form::{HeldCounts, ImportedRevision, ImportedScope};
use crate::import::record_rules::RecordRules;
use crate::import::trees::ImportedTrees;
use crate::scope_sums::ScopeSums;

// A scope while its records are read: what its head told, and what they come to.
pub struct OpenScope<'r> {
    line: u64,
    head: ScopeHead,
    kind: ScopeKind,
    told: HeldCounts,
    read: HeldCounts,
    is_readable: bool,
    sums: ScopeSums<'r>,
    last_ru: Option<EpochMs>,
    parents: HashSet<RecordKey>,
    children: Vec<Child>,
    last: Option<LastRecord>,
}

// An alive record that names a parent, which may stand before it or after it.
struct Child {
    line: u64,
    name: Box<str>,
    parent: RecordKey,
}

// The record whose revisions may follow, and the place of the last of them read.
struct LastRecord {
    address: RowAddress,
    name: Box<str>,
    record: Record,
    seq: Seq,
    revision: Option<(Box<str>, Seq)>,
}

impl LastRecord {
    fn new(address: RowAddress, name: Box<str>, record: Record, seq: Seq) -> Self {
        Self {
            address,
            name,
            record,
            seq,
            revision: None,
        }
    }

    fn address(&self) -> &RowAddress {
        &self.address
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn record(&self) -> &Record {
        &self.record
    }

    fn seq(&self) -> Seq {
        self.seq
    }

    // A revision of its read at this place, its field's name and its rev: the place of the one read before.
    fn read_revision(&mut self, place: (Box<str>, Seq)) -> Option<(Box<str>, Seq)> {
        self.revision.replace(place)
    }
}

impl<'r> OpenScope<'r> {
    pub fn new(line: u64, scope: &ImportedScope, kind: ScopeKind, registry: &'r Registry) -> Self {
        Self {
            line,
            head: scope.head().clone(),
            kind,
            told: scope.held(),
            read: HeldCounts::new(),
            is_readable: true,
            sums: ScopeSums::new(registry),
            last_ru: None,
            parents: HashSet::new(),
            children: Vec::new(),
            last: None,
        }
    }

    pub fn key(&self) -> &ScopeKey {
        self.head.key()
    }

    // One of its lines says nothing, so what they say together is not known.
    pub fn lose_line(&mut self) {
        self.is_readable = false;
    }

    // The next record, added to what the scope comes to, and what it breaks of the scope's.
    pub fn read_record(
        &mut self,
        line: u64,
        read: &Stored,
        stored: &StoredRow,
        parent_types: &HashSet<TypeId>,
    ) -> Vec<ImportRule> {
        let record = read.record();
        let type_decl = record.type_decl();
        let name = Self::name(read);
        let mut rules = Vec::new();

        if let Some(last) = &self.last
            && (
                last.record().type_decl().name(),
                last.address().key().id().canonical().as_str(),
            ) >= (type_decl.name(), read.id().canonical().as_str())
        {
            let after = last.name().into();
            rules.push(ImportRule::OutOfOrder { after });
        }
        if type_decl.scope() != self.kind {
            rules.push(ImportRule::ForeignScopeKind);
        }
        if read.seq() == Seq::ZERO || read.seq() > self.head.seq() {
            rules.push(ImportRule::SeqOutside {
                seq: read.seq().get(),
                head: self.head.seq().get(),
            });
        }

        let key = stored.address().key().clone();
        if parent_types.contains(&type_decl.id()) {
            self.parents.insert(key);
        }
        if let Some(field) = type_decl.parent().filter(|_| record.is_alive()) {
            match (record.parent(), field.target()) {
                (Some(parent), Some(target)) => self.children.push(Child {
                    line,
                    name: name.clone(),
                    parent: RecordKey::new(target, parent),
                }),
                (Some(_), None) | (None, Some(_)) | (None, None) => {
                    rules.push(ImportRule::Orphan {
                        field: field.name().into(),
                    });
                }
            }
        }

        match read {
            Stored::Row(row) => {
                self.read = self.read.with_rows(self.read.rows() + 1);
                self.last_ru = self.last_ru.max(Some(row.ru()));
            }
            Stored::Spent(_) => self.read = self.read.with_spent(self.read.spent() + 1),
        }
        self.sums.add(record, stored.hash());

        let address = stored.address().clone();
        self.last = Some(LastRecord::new(address, name, record.clone(), read.seq()));
        rules
    }

    // A superseded head of the last record's text, under the rev superseding it or before the write dropping it.
    pub fn read_revision(
        &mut self,
        read: &ImportedRevision,
    ) -> Result<(Revision, Vec<ImportRule>), ImportRule> {
        self.read = self.read.with_revisions(self.read.revisions() + 1);
        let Some(last) = &mut self.last else {
            return Err(ImportRule::RevisionAlone);
        };
        let type_decl = Arc::clone(last.record().type_decl());
        let field = type_decl.field(read.field());
        let Some(field) = field.filter(|field| matches!(field.kind(), FieldKind::Text)) else {
            let field = read.field().into();
            return Err(ImportRule::RevisionOfNoText { field });
        };

        let mut rules = Vec::new();
        let place = (Box::from(read.field()), read.rev());
        if let Some((field, rev)) = last.read_revision(place.clone())
            && (&field, rev) >= (&place.0, place.1)
        {
            let after = format!("{field} at rev {}", rev.get()).into();
            rules.push(ImportRule::OutOfOrder { after });
        }
        let text = last.record().text(field);
        let below = text.map_or(last.seq(), |text| text.rev());
        if read.rev() == Seq::ZERO || read.rev() >= below {
            rules.push(ImportRule::RevisionOutside {
                field: read.field().into(),
                rev: read.rev().get(),
                below: below.get(),
            });
        }
        if field.blank_forgets() && text.is_some_and(|text| Token::is_blank(text.text())) {
            rules.push(ImportRule::RevisionForgotten {
                field: read.field().into(),
                rev: read.rev().get(),
            });
        }
        rules.extend(RecordRules::find_length_fault(field, read.text()));

        let field = TextField::new(last.address().clone(), FieldDecl::id(field));
        let key = RevisionKey::new(field, read.rev());
        let archive = read.archive().clone();
        let revision = Revision::new(key, read.text(), archive, read.archived_at());
        Ok((revision, rules))
    }

    // The last record's name, which its revisions are found by.
    pub fn last_name(&self) -> Option<&str> {
        self.last.as_ref().map(LastRecord::name)
    }

    // What the head told against what stood after it, once that is all read.
    pub fn close(self) -> Vec<ImportFault> {
        if !self.is_readable {
            return Vec::new();
        }

        let mut rules = Vec::new();
        for (kind, told, read) in [
            ("rows", self.told.rows(), self.read.rows()),
            ("spent ids", self.told.spent(), self.read.spent()),
            ("revisions", self.told.revisions(), self.read.revisions()),
        ] {
            if told != read {
                rules.push(ImportRule::TotalOther { kind, told, read });
            }
        }
        let differences = self.sums.find_differences(&self.head);
        rules.extend(differences.into_iter().map(ImportRule::HeadOther));
        // Its rows are purged a while after its death, so one told too early would take them too early.
        if let (Some(dead_at), Some(ru)) = (ImportedTrees::death(self.head.state()), self.last_ru)
            && SkewBound::new(dead_at).is_past(ru.get())
        {
            rules.push(ImportRule::DeadBefore { dead_at, ru });
        }

        let key = self.head.key();
        let heads = rules.into_iter().map(|rule| ImportFault::new(self.line, rule).in_scope(key));
        let orphans = self.children.iter().filter(|child| !self.parents.contains(&child.parent));
        let orphans = orphans.map(|child| {
            let parent = child.parent.id().canonical().as_str().into();
            let fault = ImportFault::new(child.line, ImportRule::ParentElsewhere { parent });
            fault.in_scope(key).in_record(&child.name)
        });
        heads.chain(orphans).collect()
    }

    // A record as a fault names it: its type and its id's JCS.
    pub fn name(read: &Stored) -> Box<str> {
        let type_name = read.record().type_decl().name();
        format!("{type_name} {}", read.id().canonical().as_str()).into()
    }
}
