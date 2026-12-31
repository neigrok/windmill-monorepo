use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::Delta;
use sync_core::id::{RecordId, ScopeRef, TypeId};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::join::Joined;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::order_key::ListMember;
use sync_core::record::{Part, Record, Text};
use sync_core::seq::Seq;
use sync_core::versions::SlotVersion;

use crate::errors::BodyError;
use crate::model::confirmed_row::{ConfirmedRow, Kept};
use crate::model::cursor_rec::CursorRec;
use crate::model::intent::RecordDelta;
use crate::model::outbox_entry::EntryState;
use crate::model::references::RecordName;
use crate::queue::value::Queue;
use crate::store::entity::Entity;
use crate::store::key::{Handle, RowSet};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// Which of the law's two views of a scope: what is drawn, or what is stored, which leaves the held entries out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    Drawn,
    Stored,
}

impl ViewKind {
    // Whether an entry in a state is pending for the view: every entry that is not held, and for what is drawn a held one too.
    pub fn takes(self, state: EntryState) -> bool {
        match (self, state) {
            (Self::Drawn, EntryState::Held) => true,
            (Self::Stored, EntryState::Held) => false,
            (
                Self::Drawn | Self::Stored,
                EntryState::Ready | EntryState::Sent | EntryState::Acked,
            ) => true,
        }
    }
}

// Which of a scope's records a view holds: all of them, those of one type, those whose ids begin with one of the texts said under their type's name, or those named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewPart {
    Whole,
    OneType(TypeId),
    Beginnings(BTreeMap<Box<str>, BTreeSet<Box<str>>>),
    Named(BTreeSet<RecordName>),
}

impl ViewPart {
    // Whether a record of this name is one of them.
    pub fn holds(&self, registry: &Registry, name: &RecordName) -> bool {
        match self {
            Self::Whole => true,
            Self::OneType(type_id) => registry.type_decl_by_id(*type_id).name() == name.type_name(),
            Self::Beginnings(by_type) => {
                let beginnings = by_type.get(name.type_name());
                let (Some(beginnings), Some(id)) = (beginnings, name.id().text()) else {
                    return false;
                };

                // Every text an id begins with ends where one of its characters begins, or where the id ends. Each is looked for among the beginnings, so that many of them are not read once for each record.
                let mut ends = id.char_indices().map(|(end, _)| end).chain([id.len()]);
                ends.any(|end| beginnings.contains(&id[..end]))
            }
            Self::Named(names) => names.contains(name),
        }
    }

    // Those of them an entry of the queue still draws in a scope: by the deltas the drawn view joins, each of its own name, under a type the registry declares.
    pub(crate) fn pending(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        queue: &Queue,
    ) -> BTreeSet<RecordName> {
        let drawn_there = queue.entries().iter().flat_map(|entry| entry.drawn(scope));
        let joined = drawn_there.map(|(delta, _)| delta.name()).filter(|name| {
            registry.type_decl(name.type_name()).is_some() && self.holds(registry, name)
        });

        joined.cloned().collect()
    }

    // The rows of them in a row set: all of it, the one range of keys that a type's rows are, the part of such a range for each text its ids begin with, or the key of each record named.
    pub fn rows(&self, registry: &Registry, row_set: &RowSet) -> Vec<KeySet> {
        match self {
            Self::Whole => vec![KeySet::row_set(row_set)],
            Self::OneType(type_id) => {
                let type_name = registry.type_decl_by_id(*type_id).name();
                vec![KeySet::typed_rows(row_set, type_name)]
            }
            Self::Beginnings(by_type) => {
                let ranges = by_type.iter().flat_map(|(type_name, beginnings)| {
                    let texts = beginnings.iter();
                    texts.map(move |text| KeySet::rows_beginning(row_set, type_name, text))
                });
                ranges.collect()
            }
            Self::Named(names) => {
                let keys = names
                    .iter()
                    .map(|name| ConfirmedRow::key(row_set, name.type_name(), name.id()));
                vec![KeySet::keys(keys.collect())]
            }
        }
    }

    // What finds in the queue the entries that may draw them in a scope: every entry that writes the scope, those that touch a record of one type, or for the records named those that touch each of them there. The queue keeps a record's type and id together and its scope after them, so a type's entries are one range of any scope, and so are those whose ids begin with a text: a view keeps its own.
    pub fn writings(&self, registry: &Registry, handle: &Handle, scope: &ScopeRef) -> Vec<KeySet> {
        match self {
            Self::Whole => vec![KeySet::touching_scope(handle, scope)],
            Self::OneType(type_id) => {
                let type_name = registry.type_decl_by_id(*type_id).name();
                // A product's scope holds many types, and a tree is one scope of many that hold the same: the narrower range is asked.
                match scope {
                    ScopeRef::Product(_) | ScopeRef::Device(_) => {
                        vec![KeySet::touching_type(handle, type_name)]
                    }
                    ScopeRef::Tree(_) | ScopeRef::Overlay(_) => {
                        vec![KeySet::touching_scope(handle, scope)]
                    }
                }
            }
            Self::Beginnings(by_type) => {
                let ranges = by_type.iter().flat_map(|(type_name, beginnings)| {
                    let texts = beginnings.iter();
                    texts.map(move |text| KeySet::touching_beginning(handle, type_name, text))
                });
                ranges.collect()
            }
            Self::Named(names) => {
                let touching = names
                    .iter()
                    .map(|name| KeySet::touching_in(handle, name.type_name(), name.id(), scope));
                touching.collect()
            }
        }
    }
}

// What a view holds of one record: a record its type reads, shared with the row it came from until something is joined, or a row of a type the registry does not declare, as it came.
#[derive(Clone, Debug, PartialEq)]
enum Drawn {
    Read(Arc<Record>),
    Unread(Json),
}

// One record of a view under its name: confirmed, joined with what is pending, and without its place in the scope.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewRecord {
    name: RecordName,
    drawn: Drawn,
}

impl ViewRecord {
    // A confirmed row as a view starts from it.
    pub fn new(row: &ConfirmedRow) -> Self {
        let drawn = match row.kept() {
            Kept::Read(row) => Drawn::Read(Arc::clone(row.shared_record())),
            Kept::Unread { row, .. } => Drawn::Unread(row.clone()),
        };

        Self {
            name: RecordName::new(row.type_name(), row.id().clone()),
            drawn,
        }
    }

    // A record no confirmed row holds, as the first pending delta of its name draws it.
    pub fn unconfirmed(
        type_decl: &Arc<TypeDecl>,
        delta: &RecordDelta,
        accepted: &[SlotVersion],
    ) -> Self {
        let declared = delta.declared(type_decl, accepted);
        let record = Record::new(declared.lattices().clone());

        Self {
            name: delta.name().clone(),
            drawn: Drawn::Read(Arc::new(Self::with_pending(record, &declared, delta))),
        }
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    // The record as its type reads it; none of a row the registry declares no type for.
    pub fn record(&self) -> Option<&Record> {
        match &self.drawn {
            Drawn::Read(record) => Some(record),
            Drawn::Unread(_) => None,
        }
    }

    // Whether the view shows the record. A row of a type the registry does not declare is kept and never shown.
    pub fn is_visible(&self) -> bool {
        match &self.drawn {
            Drawn::Read(record) => record.is_visible(),
            Drawn::Unread(_) => false,
        }
    }

    // The member the record is of the list its type's records make in the order of a field: none of a record the view does not show, nor of one that holds no place there.
    pub fn member(&self, field: &str) -> Option<ListMember> {
        if !self.is_visible() {
            return None;
        }

        let mut places = self.record()?.lattices().places();
        let (_, key) = places.find(|(placed, _)| placed.name() == field)?;
        Some(ListMember::new(self.name.id().clone(), key))
    }

    // The record with a pending delta of its name joined in: the join of what its type declares, the delta's texts in place of those it held, and a command's serials over its own.
    pub fn join(&mut self, delta: &RecordDelta, accepted: &[SlotVersion]) {
        // A row kept as it came joins nothing: no delta is read under a type the registry does not declare.
        let Drawn::Read(before) = &mut self.drawn else {
            return;
        };
        let type_decl = before.type_decl();

        let declared = delta.declared(type_decl, accepted);
        let Ok(joined) = Joined::new(before, &declared) else {
            unreachable!("a delta read under a record's own type joins that record");
        };
        *before = Arc::new(Self::with_pending(joined.after(), &declared, delta));
    }

    // The record with a delta's texts and serials, which join with nothing.
    fn with_pending(record: Record, declared: &Delta, delta: &RecordDelta) -> Record {
        let mut record = record;

        // A pending text has no rev of its own yet: it stands under the rev of the head it replaces, which no view tells.
        for (field, write) in declared.texts() {
            let rev = record.text(field).map_or(Seq::ZERO, Text::rev);
            let text = Text::new(write.text(), rev, false);
            record.put_text(field, text).ok();
        }

        let type_decl = Arc::clone(record.type_decl());
        for (name, serial) in delta.serials() {
            if let Some(field) = type_decl.field(name) {
                record.put_serial(field, serial).ok();
            }
        }

        record
    }

    // The corpus's form of a view's record: its name and its parts as a row carries them, each text plain, and nothing of its place.
    pub fn canonical(&self) -> Canonical {
        let id = self.name.id();

        match &self.drawn {
            Drawn::Read(record) => {
                let declared = record.texts().map(|(field, text)| (field.name(), text.text()));
                let mut texts = declared.fold(ObjectBuilder::new(), |texts, (name, text)| {
                    texts.str(name, text)
                });
                // A text under a name the type does not declare is kept as its head came, and is plain as the others are.
                for (part, name) in record.undeclared_fields() {
                    let head = record.undeclared(part, name).filter(|_| part == Part::Texts);
                    let text = head.and_then(|head| head.get("text")).and_then(Json::as_str);
                    if let Some(text) = text {
                        texts = texts.str(name, text);
                    }
                }

                let mut written = ObjectWriter::new();
                record.write_born(&mut written);
                record.write_part(Part::Registers, &mut written);
                written.canonical("id", id.canonical());
                record.write_life(&mut written);
                written.str("t", self.name.type_name());
                record.write_part(Part::Serials, &mut written);
                if !texts.is_empty() {
                    written.json("x", &texts.object());
                }

                written.finish()
            }
            Drawn::Unread(row) => {
                let mut written = ObjectBuilder::new();
                for member in ["born", "f", "id", "life", "t", "v"] {
                    if let Some(value) = row.get(member) {
                        written = written.json(member, value.clone());
                    }
                }
                if let Some(heads) = row.get("x").and_then(Json::as_object) {
                    let mut texts = ObjectBuilder::new();
                    for (name, head) in heads.members() {
                        if let Some(text) = head.get("text").and_then(Json::as_str) {
                            texts = texts.str(name, text);
                        }
                    }
                    written = written.json("x", texts.object());
                }

                Canonical::new(&written.object())
            }
        }
    }
}

// What a store holds of a scope's records for a view: the confirmed rows of the part asked for. One read for a single type or for the records named holds their rows alone, so a scope of many records is not loaded for a few. What is queued for them is the queue's, which a decision of several scopes reads once.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewSource {
    scope: ScopeRef,
    part: ViewPart,
    rows: Vec<ConfirmedRow>,
}

impl ViewSource {
    pub fn new(scope: ScopeRef, part: ViewPart, rows: Vec<ConfirmedRow>) -> Self {
        Self { scope, part, rows }
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn part(&self) -> &ViewPart {
        &self.part
    }

    // The confirmed rows it holds, before anything that is queued.
    pub fn rows(&self) -> &[ConfirmedRow] {
        &self.rows
    }

    pub fn into_rows(self) -> Vec<ConfirmedRow> {
        self.rows
    }

    // What a slice holds of a scope in one replica; none where it lacks a body. Two levels: the scope's cursor, then the part's rows.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        scope: &ScopeRef,
        part: &ViewPart,
    ) -> Result<Option<Self>, BodyError> {
        // A scope without a cursor was never pulled: it holds no confirmed row, and what is queued for it is drawn over nothing.
        let row_set = match reader.find(&CursorRec::key(handle, scope)) {
            Found::Body(cursor) => Some(CursorRec::read(cursor, &[], registry)?.row_set()),
            Found::Absent => None,
            Found::Lacking => return Ok(None),
        };

        let rows = match &row_set {
            Some(row_set) => {
                let rows = part.rows(registry, row_set).into_iter().map(Selection::new);
                reader.select_all(&rows.collect::<Vec<Selection>>())
            }
            None => Some(Vec::new()),
        };
        let Some(rows) = rows else {
            return Ok(None);
        };

        let rows = rows.into_iter().flatten().map(|row| ConfirmedRow::read(row, &[], registry));
        let rows = rows.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;

        let source = Self::new(scope.clone(), part.clone(), rows);
        Ok(Some(source))
    }
}

// A scope's records as one of the law's views folds them, in the order of their names.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    records: Vec<ViewRecord>,
}

impl View {
    // The law's fold: the scope's confirmed rows, joined in commit order with what each entry of the queue that is pending for the view draws there. A record is joined with the deltas of its own name alone, so of a source of one type or of the records named the fold is what the whole view holds of them, over any queue that holds every entry touching them.
    pub fn new(registry: &Registry, kind: ViewKind, source: &ViewSource, queue: &Queue) -> Self {
        let part = &source.part;
        let confirmed = source.rows.iter().map(ViewRecord::new);
        let confirmed = confirmed.filter(|record| part.holds(registry, &record.name));
        let mut records: BTreeMap<RecordName, ViewRecord> =
            confirmed.map(|record| (record.name.clone(), record)).collect();

        let queued = queue.entries().iter();
        let pending = queued.filter(|entry| kind.takes(entry.state()));

        for (delta, accepted) in pending.flat_map(|entry| entry.drawn(&source.scope)) {
            // A delta of a type the registry does not declare, which a write queued under another registry may be, draws nothing.
            let name = delta.name();
            let Some(type_decl) = registry.type_decl(name.type_name()) else {
                continue;
            };
            // Nor does one of a record the source was not read for: its confirmed row is not here to be joined.
            if !part.holds(registry, name) {
                continue;
            }

            match records.entry(name.clone()) {
                Entry::Occupied(record) => record.into_mut().join(delta, accepted),
                Entry::Vacant(place) => {
                    place.insert(ViewRecord::unconfirmed(type_decl, delta, accepted));
                }
            }
        }

        Self {
            records: records.into_values().collect(),
        }
    }

    pub fn records(&self) -> &[ViewRecord] {
        &self.records
    }

    // The view with no record of these names, and every other as it was.
    pub fn without(mut self, names: &BTreeSet<RecordName>) -> Self {
        self.records.retain(|record| !names.contains(&record.name));
        self
    }

    // The view with the records of a later reading, of which it holds none itself. A view stands in the order of its names, which each lookup by a name relies on, so both are walked once and nothing is sorted.
    pub fn with_read(self, read: Self) -> Self {
        let mut read = read.records.into_iter().peekable();

        let mut records = Vec::new();
        for other in self.records {
            while let Some(record) = read.next_if(|record| record.name < other.name) {
                records.push(record);
            }
            records.push(other);
        }
        records.extend(read);

        Self { records }
    }

    // The record of a name as its type reads it; none of a name the view holds no record of.
    pub fn record(&self, name: &RecordName) -> Option<&Record> {
        let at = self.records.binary_search_by(|record| record.name.cmp(name)).ok()?;
        self.records[at].record()
    }

    // The records it shows that name a record in a field of theirs: of a parent's candidates its children, each as the view holds it.
    pub fn referring(self, via: &FieldDecl, target: &RecordId) -> Self {
        let records = self.records.into_iter().filter(|record| {
            let register = record.record().and_then(|record| record.lattices().register(via));
            let named = register.and_then(|register| RecordId::new(register.value()).ok());
            record.is_visible() && named.as_ref() == Some(target)
        });

        Self {
            records: records.collect(),
        }
    }

    // The members of a list among its records: those of a type that the view shows and that hold the order field the list is in.
    pub fn members(&self, type_name: &str, field: &str) -> Vec<ListMember> {
        let of_type = self.records.iter().filter(|record| record.name.type_name() == type_name);
        of_type.filter_map(|record| record.member(field)).collect()
    }

    // The member one record is of the list in the order of a field, found by its name: none where the view holds no such member.
    pub fn member(&self, name: &RecordName, field: &str) -> Option<ListMember> {
        let at = self.records.binary_search_by(|record| record.name.cmp(name)).ok()?;
        self.records[at].member(field)
    }

    // The record a delta names as the view would hold it with that delta joined in, as the intent of a gesture writes it.
    pub fn joined(&self, type_decl: &Arc<TypeDecl>, delta: &RecordDelta) -> ViewRecord {
        let name = delta.name();
        match self.records.binary_search_by(|record| record.name.cmp(name)) {
            Ok(at) => {
                let mut record = self.records[at].clone();
                record.join(delta, &[]);
                record
            }
            Err(_) => ViewRecord::unconfirmed(type_decl, delta, &[]),
        }
    }

    // The corpus's form: every record, and the name of each one the view shows.
    pub fn canonical(&self) -> Canonical {
        let mut view = ObjectWriter::new();

        let mut records = view.array("records");
        self.records.iter().for_each(|record| records.canonical(&record.canonical()));
        drop(records);

        let mut visible = view.array("visible");
        for record in self.records.iter().filter(|record| record.is_visible()) {
            visible.json(&record.name.to_json());
        }
        drop(visible);

        view.finish()
    }
}

// What a gesture is diffed against: the records of one reading of a scope as they are drawn, as they are stored and as their rows confirmed them. It is made once, from what the store holds of them and what is queued for them.
#[derive(Clone, Debug, PartialEq)]
pub struct Records {
    drawn: View,
    stored: View,
    // What the rows confirmed is the same fold over a queue of no entry: a change finds its own record there as it does in the other two.
    confirmed: View,
}

impl Records {
    pub fn new(registry: &Registry, source: &ViewSource, queue: &Queue) -> Self {
        let drawn = View::new(registry, ViewKind::Drawn, source, queue);
        let stored = View::new(registry, ViewKind::Stored, source, queue);
        let confirmed = View::new(registry, ViewKind::Stored, source, &Queue::new(Vec::new()));

        Self {
            drawn,
            stored,
            confirmed,
        }
    }

    // The record of a name as it is drawn: what a change is diffed against.
    pub fn drawn(&self, name: &RecordName) -> Option<&Record> {
        self.drawn.record(name)
    }

    // The record of a name as it is stored, which leaves the held entries out: what a guard stands at, and what tells a governing record dead.
    pub fn stored(&self, name: &RecordName) -> Option<&Record> {
        self.stored.record(name)
    }

    // The member a record is of the list in the order of a field, as it is drawn and as it is stored: what a drop below that record asks, found by its name and without the rest of the list.
    pub fn drawn_member(&self, name: &RecordName, field: &str) -> Option<ListMember> {
        self.drawn.member(name, field)
    }

    pub fn stored_member(&self, name: &RecordName, field: &str) -> Option<ListMember> {
        self.stored.member(name, field)
    }

    // Whether what is stored would show a record once a delta of its name is stored too: what tells a capped type grown.
    pub fn stored_would_show(&self, type_decl: &Arc<TypeDecl>, delta: &RecordDelta) -> bool {
        self.stored.joined(type_decl, delta).is_visible()
    }

    // The record of a name as its confirmed row holds it, before anything that is queued: what a text is based on. None where no row holds it, or under a type the registry does not declare.
    pub fn confirmed(&self, name: &RecordName) -> Option<&Record> {
        self.confirmed.record(name)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{RecordId, ReplicaId};

    use super::*;
    use crate::model::outbox_entry::OutboxEntry;

    fn probe_registry() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // The corpus's view vectors queue no entry of scoped predictions, so this fold is held here.
    #[test]
    fn a_scoped_entry_draws_each_projection_no_cursor_covers_and_in_its_own_scope_what_it_wrote_as_the_server_accepted_it()
     {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        let acked = |own_projection_covered: &str| {
            let entry = format!(
                r#"{{"localId":"g1/0","gestureId":"g1","lineage":"A","scope":"self/probe","state":"acked",
                    "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa","n":1,
                    "digest":"7a58e6bffafdd5527c11a456d1aaa5a10c82b60ba56a84f6504137e6e575704f",
                    "resultSeq":2,"resultEpoch":"ep-1",
                    "intent":{{"scope":"self/probe","gestureId":"g1","n":1,
                               "cmd":{{"name":"probe.capture","args":{{}}}},
                               "d":[{{"t":"card","id":"cardAAAA0001","born":"5000:0:r_aaaaaaaaaaaa",
                                      "life":["alive","5000:0:r_aaaaaaaaaaaa"],
                                      "f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"],
                                            "body":["Small print","5000:0:r_aaaaaaaaaaaa"]}}}}]}},
                    "predictions":[
                      {{"scope":"self/probe","resultSeq":2{own_projection_covered},
                        "d":[{{"t":"board","id":"b_00000002","born":"6000:0:srv","life":["alive","6000:0:srv"]}}]}},
                      {{"scope":"tree/b_00000001","resultSeq":6,"covered":true,
                        "d":[{{"t":"meta","id":"meta","f":{{"title":["Old branch","6000:0:srv"]}}}}]}},
                      {{"scope":"tree/b_00000002","resultSeq":1,
                        "d":[{{"t":"meta","id":"meta","f":{{"title":["New branch","6000:0:srv"]}}}}]}}],
                    "acceptedEffects":[
                      {{"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[
                        {{"t":"card","id":"cardAAAA0001","beforeRowSeq":null,"rowSeq":2,"slots":[
                          {{"slot":{{"kind":"born"}},"version":{{"kind":"stamp","stamp":"6000:0:srv"}}}},
                          {{"slot":{{"kind":"life"}},"version":{{"kind":"stamp","stamp":"6000:0:srv"}}}},
                          {{"slot":{{"kind":"field","name":"title"}},"version":{{"kind":"stamp","stamp":"6000:0:srv"}}}}]}}]}}]}}"#
            );
            OutboxEntry::new(
                handle.clone(),
                &registry,
                &Json::parse(entry.as_bytes()).unwrap(),
            )
            .unwrap()
        };
        let drawn = |entry: &OutboxEntry, scope: &str| {
            let scope = ScopeRef::new(scope).unwrap();
            let queue = Queue::new(vec![entry.clone()]);
            let source = ViewSource::new(scope, ViewPart::Whole, Vec::new());
            let view = View::new(&registry, ViewKind::Drawn, &source, &queue);
            view.canonical().into_string()
        };

        let awaited = acked("");
        assert_eq!(
            drawn(&awaited, "self/probe"),
            concat!(
                r#"{"records":[{"born":"6000:0:srv","id":"b_00000002","life":["alive","6000:0:srv"],"t":"board"},"#,
                r#"{"born":"6000:0:srv","f":{"body":["Small print","5000:0:r_aaaaaaaaaaaa"],"title":["Big task","6000:0:srv"]},"#,
                r#""id":"cardAAAA0001","life":["alive","6000:0:srv"],"t":"card"}],"#,
                r#""visible":[["board","b_00000002"],["card","cardAAAA0001"]]}"#
            )
        );
        assert_eq!(
            drawn(&awaited, "tree/b_00000001"),
            r#"{"records":[],"visible":[]}"#
        );
        assert_eq!(
            drawn(&awaited, "tree/b_00000002"),
            r#"{"records":[{"f":{"title":["New branch","6000:0:srv"]},"id":"meta","t":"meta"}],"visible":[["meta","meta"]]}"#
        );

        // Once a cursor covers its own scope's projection, the entry draws nothing there, and each other projection as before.
        let covered_at_home = acked(r#","covered":true"#);
        assert_eq!(
            drawn(&covered_at_home, "self/probe"),
            r#"{"records":[],"visible":[]}"#
        );
        assert_eq!(
            drawn(&covered_at_home, "tree/b_00000002"),
            drawn(&awaited, "tree/b_00000002")
        );
    }

    // Every way in which four cards may have been held or not, moved or not, and be there afterwards or not.
    #[test]
    fn a_view_that_reads_anew_what_moved_is_the_view_a_reading_of_the_whole_would_make() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();

        let card = |card: usize, title: &str| {
            let row = format!(
                r#"{{"t":"card","id":"cardAAAA000{card}","born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}},"seq":3,"rc":3000,"ru":3000}}"#
            );
            ConfirmedRow::new(
                RowSet::new(handle.clone(), scope.clone(), 0),
                &registry,
                &Json::parse(row.as_bytes()).unwrap(),
            )
            .unwrap()
        };
        let view = |cards: Vec<ConfirmedRow>| {
            let source = ViewSource::new(scope.clone(), ViewPart::Whole, cards);
            View::new(&registry, ViewKind::Drawn, &source, &Queue::new(Vec::new()))
        };

        for case in 0..8usize.pow(4) {
            let mut held = Vec::new();
            let mut moved = BTreeSet::new();
            let mut read = Vec::new();
            let mut whole = Vec::new();

            for place in 0..4 {
                let [was_held, has_moved, is_there] =
                    [0, 1, 2].map(|bit| case >> (3 * place + bit) & 1 == 1);

                if was_held {
                    held.push(card(place, "Small task"));
                }
                if has_moved {
                    let id = RecordId::named(&format!("cardAAAA000{place}"));
                    moved.insert(RecordName::new("card", id));
                }
                if has_moved && is_there {
                    read.push(card(place, "Big task"));
                    whole.push(card(place, "Big task"));
                }
                if was_held && !has_moved {
                    whole.push(card(place, "Small task"));
                }
            }

            let read_anew = view(held).without(&moved).with_read(view(read));
            assert_eq!(read_anew, view(whole), "case {case}");
        }
    }

    // A join does not care in which order its deltas come, and a text does: the store hands the queue back by its keys.
    #[test]
    fn the_pending_text_drawn_is_the_one_committed_last_in_whichever_order_the_store_hands_the_entries()
     {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/overlay/b_00000001").unwrap();

        let confirmed = br#"{"t":"mark","id":"oak","f":{"done":[true,"1000:0:r_aaaaaaaaaaaa"]},
            "x":{"memo":{"text":"Confirmed draft","rev":3,"merged":false}},"seq":3,"rc":3000,"ru":3000}"#;
        let confirmed = ConfirmedRow::new(
            RowSet::new(handle.clone(), scope.clone(), 0),
            &registry,
            &Json::parse(confirmed).unwrap(),
        )
        .unwrap();

        let rewrite = |gesture: &str,
                       commit_order: u64,
                       text: &str,
                       base: &str,
                       base_text: &str| {
            let entry = format!(
                r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"A","scope":"self/overlay/b_00000001",
                    "state":"ready","commitOrder":{commit_order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                    "intent":{{"scope":"self/overlay/b_00000001","gestureId":"{gesture}",
                               "d":[{{"t":"mark","id":"oak","x":{{"memo":{{"text":"{text}","base":{base}}}}}}}]}},
                    "baseTexts":{{"[\"mark\",\"oak\",\"memo\"]":"{base_text}"}}}}"#
            );
            OutboxEntry::new(
                handle.clone(),
                &registry,
                &Json::parse(entry.as_bytes()).unwrap(),
            )
            .unwrap()
        };
        let first = rewrite("g2", 1, "First draft", r#"{"rev":3}"#, "Confirmed draft");
        let second = rewrite(
            "g1",
            2,
            "Second draft",
            r#"{"text":"First draft"}"#,
            "First draft",
        );

        let folded = |entries: [&OutboxEntry; 2]| {
            let rows = vec![confirmed.clone()];
            let queue = Queue::new(entries.map(Clone::clone).to_vec());
            let source = ViewSource::new(scope.clone(), ViewPart::Whole, rows);
            View::new(&registry, ViewKind::Drawn, &source, &queue)
        };
        let by_key = folded([&second, &first]);
        let as_committed = folded([&first, &second]);

        assert_eq!(
            by_key.canonical().as_str(),
            r#"{"records":[{"f":{"done":[true,"1000:0:r_aaaaaaaaaaaa"]},"id":"oak","t":"mark","x":{"memo":"Second draft"}}],"visible":[["mark","oak"]]}"#
        );
        assert_eq!(by_key, as_committed);
    }

    // A queue may hold a write committed under another registry: what this one does not declare of it is kept for the push and never drawn.
    #[test]
    fn a_pending_write_draws_of_itself_only_what_the_registry_declares() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("tree/b_00000001").unwrap();

        let entry = br#"{"localId":"g1/0","gestureId":"g1","lineage":"A","scope":"tree/b_00000001","state":"ready",
            "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
            "intent":{"scope":"tree/b_00000001","gestureId":"g1","d":[
              {"t":"ghost","id":"ghost0001","f":{"title":["Ghost","5000:0:r_aaaaaaaaaaaa"]}},
              {"t":"meta","id":"meta","born":"5000:0:r_aaaaaaaaaaaa","life":["dead","5000:0:r_aaaaaaaaaaaa"],
               "f":{"title":["Big tree","5000:0:r_aaaaaaaaaaaa"],"colour":["red","5000:0:r_aaaaaaaaaaaa"]},
               "x":{"notes":{"text":"First draft","base":{"rev":0}}},
               "v":{"no":3}}]}}"#;
        let entry = OutboxEntry::new(handle, &registry, &Json::parse(entry).unwrap()).unwrap();

        let source = ViewSource::new(scope, ViewPart::Whole, Vec::new());
        let view = View::new(
            &registry,
            ViewKind::Drawn,
            &source,
            &Queue::new(vec![entry]),
        );

        assert_eq!(
            view.canonical().as_str(),
            r#"{"records":[{"f":{"title":["Big tree","5000:0:r_aaaaaaaaaaaa"]},"id":"meta","t":"meta"}],"visible":[["meta","meta"]]}"#
        );
    }

    // What follows the trees of an account reads their records out of a scope that holds far more: the fold of one type must be the whole fold's records of it.
    #[test]
    fn a_view_of_one_type_or_of_records_named_holds_what_the_whole_view_holds_of_them_and_nothing_else()
     {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();
        let row_set = RowSet::new(handle.clone(), scope.clone(), 0);

        let confirmed = |row: &str| {
            ConfirmedRow::new(
                row_set.clone(),
                &registry,
                &Json::parse(row.as_bytes()).unwrap(),
            )
        };
        let old_board = confirmed(
            r#"{"t":"board","id":"b_00000001","born":"1000:0:r_aaaaaaaaaaaa",
                "life":["alive","1000:0:r_aaaaaaaaaaaa"],"seq":1,"rc":1000,"ru":1000}"#,
        );
        let big_task = confirmed(
            r#"{"t":"card","id":"cardAAAA0001","born":"1000:0:r_aaaaaaaaaaaa",
                "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                "f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"seq":2,"rc":1000,"ru":1000}"#,
        );
        let rows = vec![old_board.unwrap(), big_task.unwrap()];

        // One write ends the old board, begins a new one, renames the card and adds a second.
        let entry = br#"{"localId":"g1/0","gestureId":"g1","lineage":"A","scope":"self/probe","state":"ready",
            "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
            "intent":{"scope":"self/probe","gestureId":"g1","d":[
              {"t":"board","id":"b_00000001","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:0:r_aaaaaaaaaaaa"]},
              {"t":"board","id":"b_00000002","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]},
              {"t":"card","id":"cardAAAA0001","f":{"title":["Small task","5000:0:r_aaaaaaaaaaaa"]}},
              {"t":"card","id":"cardAAAA0002","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]}}"#;
        let entry =
            OutboxEntry::new(handle.clone(), &registry, &Json::parse(entry).unwrap()).unwrap();

        let queue = Queue::new(vec![entry]);
        let source = |part: ViewPart| ViewSource::new(scope.clone(), part, rows.clone());
        let whole = View::new(&registry, ViewKind::Drawn, &source(ViewPart::Whole), &queue);

        let board = registry.type_decl("board").unwrap().id();
        let boards = View::new(
            &registry,
            ViewKind::Drawn,
            &source(ViewPart::OneType(board)),
            &queue,
        );

        // The new board and the renamed card by their names, and a card nothing holds: a source that holds more than was named draws the named alone.
        let named = [
            ("board", "b_00000002"),
            ("card", "cardAAAA0001"),
            ("card", "cardAAAA0009"),
        ];
        let named = named.map(|(type_name, id)| {
            RecordName::new(type_name, RecordId::new(&Json::String(id.into())).unwrap())
        });
        let named = ViewPart::Named(named.into_iter().collect());
        let named = View::new(&registry, ViewKind::Drawn, &source(named), &queue);

        // The new board by its whole id, and the cards by the second of two beginnings, the first of which only a board's id begins with.
        let begun = ViewPart::Beginnings(BTreeMap::from([
            ("board".into(), BTreeSet::from(["b_00000002".into()])),
            ("card".into(), BTreeSet::from(["b_0".into(), "card".into()])),
        ]));
        let begun_rows = begun.rows(&registry, &row_set);
        let begun_writings = begun.writings(&registry, &handle, &scope);
        let begun = View::new(&registry, ViewKind::Drawn, &source(begun), &queue);

        let types = |view: &View| -> Vec<String> {
            view.records().iter().map(|record| record.name().type_name().to_string()).collect()
        };
        assert_eq!(types(&whole), ["board", "board", "card", "card"]);
        assert_eq!(boards.records(), &whole.records()[..2]);
        assert_eq!(named.records(), &whole.records()[1..3]);
        assert_eq!(begun.records(), &whole.records()[1..]);

        assert_eq!(
            begun_rows,
            [
                KeySet::rows_beginning(&row_set, "board", "b_00000002"),
                KeySet::rows_beginning(&row_set, "card", "b_0"),
                KeySet::rows_beginning(&row_set, "card", "card"),
            ]
        );
        assert_eq!(
            begun_writings,
            [
                KeySet::touching_beginning(&handle, "board", "b_00000002"),
                KeySet::touching_beginning(&handle, "card", "b_0"),
                KeySet::touching_beginning(&handle, "card", "card"),
            ]
        );
        // A product's scope is asked for the entries of the type, and one tree of many for its own.
        let tree = ScopeRef::new("tree/t_00000001").unwrap();
        let of_boards = ViewPart::OneType(board);
        assert_eq!(
            [&scope, &tree].map(|scope| of_boards.writings(&registry, &handle, scope)),
            [
                [KeySet::touching_type(&handle, "board")],
                [KeySet::touching_scope(&handle, &tree)],
            ]
        );
        assert_eq!(
            boards.canonical().as_str(),
            concat!(
                r#"{"records":[{"born":"1000:0:r_aaaaaaaaaaaa","id":"b_00000001","life":["dead","5000:0:r_aaaaaaaaaaaa"],"t":"board"},"#,
                r#"{"born":"5000:0:r_aaaaaaaaaaaa","id":"b_00000002","life":["alive","5000:0:r_aaaaaaaaaaaa"],"t":"board"}],"#,
                r#""visible":[["board","b_00000002"]]}"#
            )
        );
    }
}
