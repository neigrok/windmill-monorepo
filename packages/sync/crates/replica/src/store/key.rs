use std::sync::Arc;

use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::order_key::OrderKey;

use crate::errors::{KeyBytesError, KeyError};

// The store's own name for a replica: the id it was created with, which a re-identify leaves alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Handle(Box<str>);

impl Handle {
    pub fn new(created_as: &ReplicaId) -> Self {
        Self(created_as.as_str().into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Who else holds what a table's bodies say, which decides what follows one that does not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    // The server holds it too: the scope is forgotten in its replica and pulled again.
    Server,
    // Nothing else holds it: the store's engine stops, and no build drops the body.
    Nothing,
    // A notice hides only itself.
    Notice,
    // A device row's value is its product's to read.
    Product,
}

// The tables of a local database, by the names the law gives their records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    DeviceMeta,
    ReplicaMeta,
    ConfirmedRow,
    SpentId,
    CursorRec,
    KnownScope,
    OutboxEntry,
    Notice,
    DeviceRow,
    ReversibleAct,
    InverseRequest,
    CancellationReceipt,
}

impl Table {
    pub const ALL: [Self; 12] = [
        Self::DeviceMeta,
        Self::ReplicaMeta,
        Self::ConfirmedRow,
        Self::SpentId,
        Self::CursorRec,
        Self::KnownScope,
        Self::OutboxEntry,
        Self::Notice,
        Self::DeviceRow,
        Self::ReversibleAct,
        Self::InverseRequest,
        Self::CancellationReceipt,
    ];

    // The tables that hold what a replica followed of the server, which it holds too: a scope's rows, staged ones among them, its spent ids, its cursor and what is known of its end.
    pub fn followed() -> [Self; 4] {
        [
            Self::ConfirmedRow,
            Self::SpentId,
            Self::CursorRec,
            Self::KnownScope,
        ]
    }

    // The tables whose records carry a gesture id, of any replica: an entry, a notice, a journaled act, a request and a cancellation.
    pub fn gesture_holders() -> [Self; 5] {
        [
            Self::OutboxEntry,
            Self::Notice,
            Self::ReversibleAct,
            Self::InverseRequest,
            Self::CancellationReceipt,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DeviceMeta => "DeviceMeta",
            Self::ReplicaMeta => "ReplicaMeta",
            Self::ConfirmedRow => "ConfirmedRow",
            Self::SpentId => "SpentId",
            Self::CursorRec => "CursorRec",
            Self::KnownScope => "KnownScope",
            Self::OutboxEntry => "OutboxEntry",
            Self::Notice => "Notice",
            Self::DeviceRow => "DeviceRow",
            Self::ReversibleAct => "ReversibleAct",
            Self::InverseRequest => "InverseRequest",
            Self::CancellationReceipt => "CancellationReceipt",
        }
    }

    // The byte a table's keys and search keys begin with in a store. Stored keys hold it, so a table keeps its number for good.
    pub fn number(self) -> u8 {
        match self {
            Self::DeviceMeta => 1,
            Self::ReplicaMeta => 2,
            Self::ConfirmedRow => 3,
            Self::SpentId => 4,
            Self::CursorRec => 5,
            Self::KnownScope => 6,
            Self::OutboxEntry => 7,
            Self::Notice => 8,
            Self::DeviceRow => 9,
            Self::ReversibleAct => 10,
            Self::InverseRequest => 11,
            Self::CancellationReceipt => 12,
        }
    }

    pub fn numbered(number: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|table| table.number() == number)
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|table| table.name() == name)
    }

    // What stands in each place of a key the table writes, in order. A key of other parts is no key of its.
    pub fn key_parts(self) -> &'static [PartKind] {
        match self {
            Self::DeviceMeta => &[],
            Self::ReplicaMeta => &[PartKind::Handle],
            Self::ConfirmedRow => &[
                PartKind::Handle,
                PartKind::Scope,
                PartKind::Number,
                PartKind::Text,
                PartKind::Text,
            ],
            Self::SpentId => &[
                PartKind::Handle,
                PartKind::Scope,
                PartKind::Text,
                PartKind::Text,
            ],
            Self::CursorRec | Self::KnownScope => &[PartKind::Handle, PartKind::Scope],
            Self::OutboxEntry | Self::DeviceRow => {
                &[PartKind::Handle, PartKind::Text, PartKind::Text]
            }
            Self::Notice
            | Self::ReversibleAct
            | Self::InverseRequest
            | Self::CancellationReceipt => &[PartKind::Handle, PartKind::Text],
        }
    }

    pub fn holder(self) -> Holder {
        match self {
            Self::ConfirmedRow | Self::SpentId | Self::CursorRec | Self::KnownScope => {
                Holder::Server
            }
            Self::DeviceMeta
            | Self::ReplicaMeta
            | Self::OutboxEntry
            | Self::ReversibleAct
            | Self::InverseRequest
            | Self::CancellationReceipt => Holder::Nothing,
            Self::Notice => Holder::Notice,
            Self::DeviceRow => Holder::Product,
        }
    }
}

// What stands in one place of a table's keys, as far as a key tells without its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    // The handle of the replica whose record it is, which every key but the device's own begins with.
    Handle,
    Scope,
    Number,
    Text,
}

// One part of a key. A number orders before any text, and a text by its UTF-8 bytes, in every store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyPart {
    Number(u64),
    Text(Box<str>),
}

impl KeyPart {
    // The byte a part's kind is written as, a number's below a text's.
    pub const NUMBER: u8 = 0x01;
    pub const TEXT: u8 = 0x02;
    // The byte no part begins with and no text holds: written after a key's bytes, it orders past every key they begin.
    pub const PAST: u8 = 0xFF;

    pub fn text(text: &str) -> Self {
        Self::Text(text.into())
    }

    // Written after the parts before it, as a store orders it: its kind, then a number as eight bytes, the greatest first, or a text as its UTF-8 bytes.
    fn write(&self, bytes: &mut Vec<u8>) {
        match self {
            Self::Number(number) => {
                bytes.push(Self::NUMBER);
                bytes.extend(number.to_be_bytes());
            }
            Self::Text(text) => {
                bytes.push(Self::TEXT);
                // A zero byte ends the text, so one the text holds is followed by the byte that follows no end.
                for (piece, between) in text.split('\0').enumerate() {
                    if piece > 0 {
                        bytes.extend([0, Self::PAST]);
                    }
                    bytes.extend_from_slice(between.as_bytes());
                }

                bytes.push(0);
            }
        }
    }

    // The parts as a store orders them, under the number of the table whose key or search key they are.
    fn write_all(table: Table, parts: &[Self]) -> Vec<u8> {
        let mut bytes = vec![table.number()];
        for part in parts {
            part.write(&mut bytes);
        }

        bytes
    }

    // The parts that follow the table's number in the bytes of a key or of a search key.
    fn read_all(bytes: &[u8]) -> Result<Vec<Self>, KeyBytesError> {
        let mut parts = Vec::new();
        let mut at = 1;
        while let Some(kind) = bytes.get(at) {
            let rest = &bytes[at + 1..];

            if *kind == Self::NUMBER {
                let eight = rest.first_chunk::<8>().ok_or(KeyBytesError::new(at))?;
                parts.push(Self::Number(u64::from_be_bytes(*eight)));
                at += 1 + eight.len();
                continue;
            }

            if *kind != Self::TEXT {
                return Err(KeyBytesError::new(at));
            }

            // The text runs to the first zero byte that the byte after it does not make part of the text.
            let mut text = Vec::new();
            let mut read = 0;
            loop {
                let zero = rest[read..].iter().position(|byte| *byte == 0);
                let zero = read + zero.ok_or(KeyBytesError::new(at))?;
                text.extend_from_slice(&rest[read..zero]);

                if rest.get(zero + 1) != Some(&Self::PAST) {
                    read = zero;
                    break;
                }
                text.push(0);
                read = zero + 2;
            }

            let text = String::from_utf8(text).map_err(|_| KeyBytesError::new(at))?;
            parts.push(Self::Text(text.into()));
            at += 1 + read + 1;
        }

        Ok(parts)
    }

    // An id as keys hold it: its canonical text, so that ids order in a key as rows order.
    pub fn id(id: &RecordId) -> Self {
        Self::text(id.canonical().as_str())
    }

    // The part as a canonical device names a member by it: a text as it is, a number in decimal.
    pub fn name(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.to_string(),
        }
    }
}

// Where one body is kept: its table and the parts that name it there, composed by the entity it holds. A copy shares them. The bytes stand first, so two keys are told apart by one comparison of bytes, and in the order a store holds them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    bytes: Arc<[u8]>,
    table: Table,
    parts: Arc<[KeyPart]>,
}

impl Key {
    pub fn new(table: Table, parts: Vec<KeyPart>) -> Self {
        Self {
            bytes: KeyPart::write_all(table, &parts).into(),
            table,
            parts: parts.into(),
        }
    }

    // A key from the bytes a store hands back. Only what `bytes` writes is one, since no host builds a key.
    pub fn read(bytes: &[u8]) -> Result<Self, KeyBytesError> {
        let numbered = bytes.first().and_then(|number| Table::numbered(*number));
        let table = numbered.ok_or(KeyBytesError::new(0))?;

        Ok(Self {
            bytes: bytes.into(),
            table,
            parts: KeyPart::read_all(bytes)?.into(),
        })
    }

    pub fn table(&self) -> Table {
        self.table
    }

    pub fn parts(&self) -> &[KeyPart] {
        &self.parts
    }

    // The key as a store holds and orders it: its table's number, then each part. The order of two keys is the order of their bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    // Held against its table: each part what the table's keys hold in its place, and no part after the last. No body is read under a key that fails here.
    pub fn judge(&self) -> Result<(), KeyError> {
        let kinds = self.table.key_parts();
        for (part, kind) in kinds.iter().enumerate() {
            let held = match kind {
                PartKind::Handle => self.handle().map(|_| ()),
                PartKind::Scope => self.scope(part).map(|_| ()),
                PartKind::Number => self.number(part, "a whole number").map(|_| ()),
                PartKind::Text => self.text(part, "a text").map(|_| ()),
            };
            held?;
        }

        if self.parts.len() > kinds.len() {
            let past_the_last = kinds.len();
            return Err(KeyError::new(
                self.table,
                past_the_last,
                "one its table writes",
            ));
        }

        Ok(())
    }

    // The key of the same record in another replica's part of its table: every part after the handle stands.
    pub fn under(&self, handle: &Handle) -> Self {
        let named = self.parts.iter().skip(1).cloned();
        let parts = [KeyPart::text(handle.as_str())].into_iter().chain(named);
        Self::new(self.table, parts.collect())
    }

    // How many parts two keys begin alike with: the place of the first in which they differ.
    pub fn shared_parts(&self, other: &Self) -> usize {
        let parts = self.parts.iter().zip(&*other.parts);
        parts.take_while(|(one, another)| one == another).count()
    }

    pub fn text(&self, part: usize, names: &'static str) -> Result<&str, KeyError> {
        match self.parts.get(part) {
            Some(KeyPart::Text(text)) => Ok(text),
            Some(KeyPart::Number(_)) | None => Err(KeyError::new(self.table, part, names)),
        }
    }

    pub fn number(&self, part: usize, names: &'static str) -> Result<u64, KeyError> {
        match self.parts.get(part) {
            Some(KeyPart::Number(number)) => Ok(*number),
            Some(KeyPart::Text(_)) | None => Err(KeyError::new(self.table, part, names)),
        }
    }

    // The handle every key of a replica's body begins with.
    pub fn handle(&self) -> Result<Handle, KeyError> {
        let text = self.text(0, "a replica's handle")?;
        let created_as =
            ReplicaId::new(text).map_err(|_| KeyError::new(self.table, 0, "a replica's handle"))?;
        Ok(Handle::new(&created_as))
    }

    pub fn scope(&self, part: usize) -> Result<ScopeRef, KeyError> {
        let text = self.text(part, "a scope")?;
        ScopeRef::new(text).map_err(|_| KeyError::new(self.table, part, "a scope"))
    }
}

// One set of a scope's confirmed rows in a replica: the scope's current rows or a boot's staging, by generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowSet {
    handle: Handle,
    scope: ScopeRef,
    generation: u64,
}

impl RowSet {
    pub fn new(handle: Handle, scope: ScopeRef, generation: u64) -> Self {
        Self {
            handle,
            scope,
            generation,
        }
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    // What every key of the set begins with.
    pub fn parts(&self) -> Vec<KeyPart> {
        vec![
            KeyPart::text(self.handle.as_str()),
            KeyPart::text(&self.scope.to_string()),
            KeyPart::Number(self.generation),
        ]
    }
}

// One way a body is looked for besides its key. Each kind begins with its own name, so no two kinds share a range.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SearchKey(Vec<KeyPart>);

impl SearchKey {
    // What the places of one list begin with: an order field of a type, in a row set.
    pub fn list(row_set: &RowSet, type_name: &str, field: &str) -> Self {
        let mut parts = vec![KeyPart::text("place")];
        parts.extend(row_set.parts());
        parts.extend([KeyPart::text(type_name), KeyPart::text(field)]);
        Self(parts)
    }

    // A record's place in a list. Members with equal keys keep the order of their own keys, which is the rows'.
    pub fn place(row_set: &RowSet, type_name: &str, field: &str, key: &OrderKey) -> Self {
        Self::list(row_set, type_name, field).then(KeyPart::text(key.as_str()))
    }

    // What the places the queue writes in one list begin with: an order field of a type, in the scope an entry writes.
    pub fn queued_list(handle: &Handle, scope: &ScopeRef, type_name: &str, field: &str) -> Self {
        let scope = scope.to_string();
        let parts = ["placed", handle.as_str(), &scope, type_name, field].map(KeyPart::text);
        Self(parts.to_vec())
    }

    pub fn queued_place(
        handle: &Handle,
        scope: &ScopeRef,
        type_name: &str,
        field: &str,
        key: &OrderKey,
    ) -> Self {
        Self::queued_list(handle, scope, type_name, field).then(KeyPart::text(key.as_str()))
    }

    // The children of one type that name a parent.
    pub fn parent(row_set: &RowSet, child_type: &str, parent: &RecordId) -> Self {
        let mut parts = vec![KeyPart::text("parent")];
        parts.extend(row_set.parts());
        parts.extend([KeyPart::text(child_type), KeyPart::id(parent)]);
        Self(parts)
    }

    // What the queue's keys for the records of one type and id begin with, which then name the scope each lives in.
    pub fn touching(handle: &Handle, type_name: &str, id: &RecordId) -> Self {
        Self(vec![
            KeyPart::text("touched"),
            KeyPart::text(handle.as_str()),
            KeyPart::text(type_name),
            KeyPart::id(id),
        ])
    }

    // A record an entry's writing names or refers to, and last the scope that record lives in.
    pub fn touched(handle: &Handle, type_name: &str, id: &RecordId, scope: &ScopeRef) -> Self {
        Self::touching(handle, type_name, id).then(KeyPart::text(&scope.to_string()))
    }

    // A scope an entry writes, whether or not its writing names a record there.
    pub fn written(handle: &Handle, scope: &ScopeRef) -> Self {
        let scope = scope.to_string();
        Self(["written", handle.as_str(), &scope].map(KeyPart::text).to_vec())
    }

    // What the standings of one state begin with, which then order as they were committed.
    pub fn state(handle: &Handle, state: &str) -> Self {
        Self(vec![
            KeyPart::text("standing"),
            KeyPart::text(handle.as_str()),
            KeyPart::text(state),
        ])
    }

    pub fn standing(handle: &Handle, state: &str, commit_order: u64) -> Self {
        Self::state(handle, state).then(KeyPart::Number(commit_order))
    }

    // What a replica's holds begin with, which then order by their deadlines.
    pub fn holds(handle: &Handle) -> Self {
        Self(vec![KeyPart::text("due"), KeyPart::text(handle.as_str())])
    }

    pub fn due(handle: &Handle, release_at: u64) -> Self {
        Self::holds(handle).then(KeyPart::Number(release_at))
    }

    // What the positions of a replica's notices begin with, which then order as the notices were written.
    pub fn positions(handle: &Handle) -> Self {
        Self(vec![
            KeyPart::text("position"),
            KeyPart::text(handle.as_str()),
        ])
    }

    pub fn position(handle: &Handle, position: u64) -> Self {
        Self::positions(handle).then(KeyPart::Number(position))
    }

    // The device rows of one kind, which is the name their product declares them under: a pattern of keys is no range of them.
    pub fn kind(handle: &Handle, product: &str, kind: &str) -> Self {
        Self(["kind", handle.as_str(), product, kind].map(KeyPart::text).to_vec())
    }

    // A gesture id a body holds, without the handle: an id is taken on the device, whichever replica holds it.
    pub fn gesture(gesture: &GestureId) -> Self {
        Self(vec![
            KeyPart::text("gesture"),
            KeyPart::text(gesture.as_str()),
        ])
    }

    // A record a journaled act read before it wrote: the scope it was read in, then the record.
    pub fn preimage(handle: &Handle, scope: &ScopeRef, type_name: &str, id: &RecordId) -> Self {
        let scope = scope.to_string();
        let parts = ["preimage", handle.as_str(), &scope, type_name].map(KeyPart::text);
        Self(parts.to_vec()).then(KeyPart::id(id))
    }

    pub fn then(mut self, part: KeyPart) -> Self {
        self.0.push(part);
        self
    }

    pub fn parts(&self) -> &[KeyPart] {
        &self.0
    }

    // The search key as a store's index holds and orders it, under the number of the table whose record it finds.
    pub fn bytes(&self, table: Table) -> Vec<u8> {
        KeyPart::write_all(table, &self.0)
    }

    // A search key from the bytes a table's index hands back with a record it met there. Bytes under another table's number are no search key of this one.
    pub fn read(table: Table, bytes: &[u8]) -> Result<Self, KeyBytesError> {
        if bytes.first() != Some(&table.number()) {
            return Err(KeyBytesError::new(0));
        }

        Ok(Self(KeyPart::read_all(bytes)?))
    }
}

// A run of keys or of search keys: each that begins with `within`, its next parts after `after` and up to `through`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Range {
    within: Vec<KeyPart>,
    after: Option<Vec<KeyPart>>,
    through: Option<Vec<KeyPart>>,
}

impl Range {
    pub fn new(within: Vec<KeyPart>) -> Self {
        Self {
            within,
            after: None,
            through: None,
        }
    }

    pub fn with_after(self, after: Vec<KeyPart>) -> Self {
        Self {
            after: Some(after),
            ..self
        }
    }

    pub fn with_through(self, through: Vec<KeyPart>) -> Self {
        Self {
            through: Some(through),
            ..self
        }
    }

    // The run narrowed to the keys whose next part is a text that goes on from another: past that one, and through the same with the greatest character behind it. It leaves out a text that goes on with that character, which no id and no scope does.
    pub fn with_text_beginning(self, beginning: &str) -> Self {
        Self {
            after: Some(vec![KeyPart::text(beginning)]),
            through: Some(vec![KeyPart::text(&format!("{beginning}\u{10FFFF}"))]),
            ..self
        }
    }

    // The run narrowed to the keys whose next part is the id of a string that begins with a text, which is how that id's canonical form opens.
    pub fn with_id_beginning(self, beginning: &str) -> Self {
        let whole = RecordId::named(beginning);
        let canonical = whole.canonical().as_str();
        let opening = canonical.strip_suffix('"').unwrap_or(canonical);

        self.with_text_beginning(opening)
    }

    pub fn within(&self) -> &[KeyPart] {
        &self.within
    }

    pub fn after(&self) -> Option<&[KeyPart]> {
        self.after.as_deref()
    }

    pub fn through(&self) -> Option<&[KeyPart]> {
        self.through.as_deref()
    }

    pub fn holds(&self, parts: &[KeyPart]) -> bool {
        let Some(rest) = parts.strip_prefix(self.within.as_slice()) else {
            return false;
        };
        let leading = |bound: &[KeyPart]| &rest[..rest.len().min(bound.len())];

        let past_after = self.after.as_deref().is_none_or(|after| leading(after) > after);
        let up_to_through =
            self.through.as_deref().is_none_or(|through| leading(through) <= through);
        past_after && up_to_through
    }

    // The least bytes a key of the range may have, among a table's keys or its search keys. Past `after`, they order past every key it begins.
    pub fn lower(&self, table: Table) -> Vec<u8> {
        let mut bytes = KeyPart::write_all(table, &self.within);
        if let Some(after) = &self.after {
            after.iter().for_each(|part| part.write(&mut bytes));
            bytes.push(KeyPart::PAST);
        }

        bytes
    }

    // The bytes every key of the range orders below, and no other key that orders at or above `lower`.
    pub fn upper(&self, table: Table) -> Vec<u8> {
        let mut bytes = KeyPart::write_all(table, &self.within);
        self.through.iter().flatten().for_each(|part| part.write(&mut bytes));
        bytes.push(KeyPart::PAST);

        bytes
    }
}

#[cfg(test)]
mod tests {
    use std::iter;

    use super::*;

    // Parts chosen to break an order of bytes: an empty text, texts that begin one another, zero bytes, the ends of each UTF-8 length.
    fn breaking_parts() -> Vec<KeyPart> {
        let texts = [
            "",
            "\0",
            "\0\0",
            "\0a",
            "\u{1}",
            "a",
            "a\0",
            "a\0b",
            "a\u{1}",
            "ab",
            "b",
            "\u{7f}",
            "\u{80}",
            "\u{e9}",
            "\u{ff}",
            "\u{7ff}",
            "\u{800}",
            "\u{ffff}",
            "\u{10000}",
            "\u{10ffff}",
        ];
        let numbers = [0, 1, 255, 256, u64::MAX - 1, u64::MAX];

        let numbers = numbers.into_iter().map(KeyPart::Number);
        numbers.chain(texts.into_iter().map(KeyPart::text)).collect()
    }

    // Every key of no part, of one and of two of the breaking parts, in two tables that stand side by side.
    fn breaking_keys() -> Vec<Key> {
        let parts = breaking_parts();
        let of_one = parts.iter().map(|part| vec![part.clone()]);
        let of_two = parts
            .iter()
            .flat_map(|first| parts.iter().map(move |second| vec![first.clone(), second.clone()]));
        let lists: Vec<Vec<KeyPart>> = iter::once(Vec::new()).chain(of_one).chain(of_two).collect();

        let tables = [Table::DeviceRow, Table::ReversibleAct];
        let keys = tables
            .iter()
            .flat_map(|table| lists.iter().map(move |parts| Key::new(*table, parts.clone())));
        keys.collect()
    }

    #[test]
    fn a_key_is_its_tables_number_and_each_part_under_its_kind_and_reads_back_as_itself() {
        let parts = vec![
            KeyPart::text("rp"),
            KeyPart::text(""),
            KeyPart::Number(258),
            KeyPart::text("a\0b"),
        ];
        let key = Key::new(Table::DeviceRow, parts);

        let bytes = key.bytes();

        #[rustfmt::skip]
        let written = [
            0x09,
            0x02, b'r', b'p', 0x00,
            0x02, 0x00,
            0x01, 0, 0, 0, 0, 0, 0, 0x01, 0x02,
            0x02, b'a', 0x00, 0xFF, b'b', 0x00,
        ];
        assert_eq!(bytes, written);
        assert_eq!(Key::read(bytes), Ok(key.clone()));
        assert_eq!(
            Table::ALL.map(Table::number),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
        );
    }

    #[test]
    fn keys_order_as_their_parts_and_as_their_bytes_over_parts_chosen_to_break_it() {
        let keys = breaking_keys();
        let written: Vec<&[u8]> = keys.iter().map(Key::bytes).collect();

        let mut out_of_order = Vec::new();
        let mut begun_otherwise = Vec::new();
        for (key, bytes) in keys.iter().zip(&written) {
            let named = (key.table(), key.parts());
            for (other, other_bytes) in keys.iter().zip(&written) {
                let order = named.cmp(&(other.table(), other.parts()));
                if order != bytes.cmp(other_bytes) || order != key.cmp(other) {
                    out_of_order.push((key, other));
                }

                // A key begins another where its bytes begin the other's and a part follows them: `PAST` there is a zero byte inside a text.
                let begins = key.table() == other.table() && other.parts().starts_with(key.parts());
                let followed = other_bytes.strip_prefix(*bytes);
                if begins != followed.is_some_and(|rest| rest.first() != Some(&KeyPart::PAST)) {
                    begun_otherwise.push((key, other));
                }
            }
        }

        assert_eq!(keys.len(), 1406);
        assert_eq!(out_of_order, []);
        assert_eq!(begun_otherwise, []);
    }

    #[test]
    fn every_key_reads_back_from_its_bytes_and_a_search_key_is_written_as_the_key_of_its_parts() {
        let keys = breaking_keys();

        let read_otherwise = keys.iter().filter(|key| Key::read(key.bytes()).as_ref() != Ok(*key));
        assert_eq!(read_otherwise.collect::<Vec<_>>(), [] as [&Key; 0]);

        let gesture = SearchKey::gesture(&GestureId::new("g_0001"));
        let as_a_key = Key::new(Table::Notice, gesture.parts().to_vec());
        let in_the_notices_index = gesture.bytes(Table::Notice);
        assert_eq!(in_the_notices_index, as_a_key.bytes());

        // An index hands it back as it was written, and it is a search key of the table whose number it stands under.
        assert_eq!(
            SearchKey::read(Table::Notice, &in_the_notices_index),
            Ok(gesture)
        );
        assert_eq!(
            SearchKey::read(Table::ReversibleAct, &in_the_notices_index),
            Err(KeyBytesError::new(0))
        );
        assert_eq!(
            SearchKey::read(Table::Notice, &in_the_notices_index[..3]),
            Err(KeyBytesError::new(1))
        );
    }

    #[test]
    fn a_ranges_two_bounds_hold_the_keys_its_parts_hold_and_no_other() {
        let keys = breaking_keys();
        let written: Vec<&[u8]> = keys.iter().map(Key::bytes).collect();
        let table = Table::DeviceRow;

        let parts = breaking_parts();
        let withins = [
            Vec::new(),
            vec![KeyPart::text("")],
            vec![KeyPart::text("a")],
            vec![KeyPart::text("a\0")],
            vec![KeyPart::Number(u64::MAX)],
        ];
        let bounds: Vec<Option<Vec<KeyPart>>> = iter::once(None)
            .chain(iter::once(Some(Vec::new())))
            .chain(parts.iter().map(|part| Some(vec![part.clone()])))
            .collect();

        let mut ranges = 0;
        let mut held_otherwise = Vec::new();
        for within in &withins {
            for after in &bounds {
                for through in &bounds {
                    let range = Range::new(within.clone());
                    let range = match after {
                        Some(after) => range.with_after(after.clone()),
                        None => range,
                    };
                    let range = match through {
                        Some(through) => range.with_through(through.clone()),
                        None => range,
                    };
                    ranges += 1;

                    let lower = range.lower(table);
                    let upper = range.upper(table);
                    for (key, bytes) in keys.iter().zip(&written) {
                        let held = key.table() == table && range.holds(key.parts());
                        let between = *lower <= **bytes && **bytes < *upper;
                        if held != between {
                            held_otherwise.push((range.clone(), key));
                        }
                    }
                }
            }
        }

        assert_eq!(ranges, 3920);
        assert_eq!(held_otherwise, []);
    }

    #[test]
    fn bytes_that_no_key_is_written_as_are_refused_where_they_stop_being_a_key() {
        let cut_number = [0x09, 0x01, 0, 0, 0, 0, 0, 0, 0];
        let text_never_ended = [0x09, 0x02, b'a'];
        let zero_byte_never_ended = [0x09, 0x02, b'a', 0x00, 0xFF];
        let text_not_utf8 = [0x09, 0x02, 0xC3, 0x00];
        let second_part_of_no_kind = [0x09, 0x02, b'a', 0x00, 0x03];

        assert_eq!(Key::read(&[]), Err(KeyBytesError::new(0)));
        assert_eq!(Key::read(&[0x00]), Err(KeyBytesError::new(0)));
        assert_eq!(Key::read(&[0x0D]), Err(KeyBytesError::new(0)));
        assert_eq!(Key::read(&[0x09, 0xFF]), Err(KeyBytesError::new(1)));
        assert_eq!(Key::read(&cut_number), Err(KeyBytesError::new(1)));
        assert_eq!(Key::read(&text_never_ended), Err(KeyBytesError::new(1)));
        assert_eq!(
            Key::read(&zero_byte_never_ended),
            Err(KeyBytesError::new(1))
        );
        assert_eq!(Key::read(&text_not_utf8), Err(KeyBytesError::new(1)));
        assert_eq!(
            Key::read(&second_part_of_no_kind),
            Err(KeyBytesError::new(4))
        );
    }

    // Every text of up to five pieces, each a byte that ends, breaks or carries a part on, or a whole number.
    #[test]
    fn bytes_that_read_as_a_key_are_the_bytes_that_key_writes() {
        let number: &[u8] = &[0x01, 0, 0, 0, 0, 0, 0, 0, 0x02];
        let pieces: [&[u8]; 8] = [
            &[0x00],
            &[0x01],
            &[0x02],
            b"a",
            &[0xC3],
            &[0xA9],
            &[0xFF],
            number,
        ];

        let mut texts: Vec<Vec<u8>> = vec![vec![Table::DeviceRow.number()]];
        let mut longest = texts.clone();
        for _ in 0..5 {
            let longer =
                longest.iter().flat_map(|text| pieces.map(|piece| [&text[..], piece].concat()));
            longest = longer.collect();
            texts.extend_from_slice(&longest);
        }

        let read = texts.iter().filter_map(|text| Some((text, Key::read(text).ok()?)));
        let read: Vec<(&Vec<u8>, Key)> = read.collect();
        let written_otherwise = read.iter().filter(|(text, key)| {
            let written = Key::new(key.table(), key.parts().to_vec());
            written.bytes() != text.as_slice() || written != *key
        });

        assert_eq!(written_otherwise.count(), 0);
        assert_eq!((texts.len(), read.len()), (37_449, 144));
    }
}
