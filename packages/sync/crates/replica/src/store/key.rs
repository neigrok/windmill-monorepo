use std::borrow::Cow;
use std::ffi::CStr;
use std::fmt;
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

impl PartKind {
    // What stands there, as a refusal says it.
    fn names(self) -> &'static str {
        match self {
            Self::Handle => "a replica's handle",
            Self::Scope => "a scope",
            Self::Number => "a whole number",
            Self::Text => "a text",
        }
    }

    fn holds(self, part: &KeyPart<'_>) -> bool {
        match (self, part) {
            (Self::Handle, KeyPart::Text(text)) => ReplicaId::new(text).is_ok(),
            (Self::Scope, KeyPart::Text(text)) => ScopeRef::new(text).is_ok(),
            (Self::Number, KeyPart::Number(_)) | (Self::Text, KeyPart::Text(_)) => true,
            (Self::Handle | Self::Scope | Self::Text, KeyPart::Number(_))
            | (Self::Number, KeyPart::Text(_)) => false,
        }
    }
}

// One part of a key. A number orders before any text, and a text by its UTF-8 bytes, in every store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyPart<'k> {
    Number(u64),
    Text(Cow<'k, str>),
}

impl<'k> KeyPart<'k> {
    // The byte a part's kind is written as, a number's below a text's.
    pub const NUMBER: u8 = 0x01;
    pub const TEXT: u8 = 0x02;
    // The byte no part begins with and no text holds: written after a key's bytes, it orders past every key they begin.
    pub const PAST: u8 = 0xFF;

    pub fn text(text: &'k str) -> Self {
        Self::Text(text.into())
    }

    // An id as keys hold it: its canonical text, so that ids order in a key as rows order.
    pub fn id(id: &'k RecordId) -> Self {
        Self::text(id.canonical().as_str())
    }

    pub fn scope(scope: &ScopeRef) -> Self {
        Self::Text(scope.to_string().into())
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

    // How many bytes it is written as, but for the zero bytes that its text holds.
    fn length(&self) -> usize {
        match self {
            Self::Number(_) => 1 + size_of::<u64>(),
            Self::Text(text) => text.len() + 2,
        }
    }

    // Parts one after another, after the bytes that stand before them.
    fn write_all(before: &[u8], parts: &[KeyPart<'_>]) -> Vec<u8> {
        let length: usize = parts.iter().map(KeyPart::length).sum();
        let mut bytes = Vec::with_capacity(before.len() + length);

        bytes.extend_from_slice(before);
        parts.iter().for_each(|part| part.write(&mut bytes));
        bytes
    }

    // The place after the part written at a place: a text runs to the first zero byte that the byte after it does not make part of the text.
    fn end(bytes: &[u8], at: usize) -> Option<usize> {
        match *bytes.get(at)? {
            Self::NUMBER => Some(at + 1 + size_of::<u64>()).filter(|end| *end <= bytes.len()),
            Self::TEXT => {
                let mut from = at + 1;
                loop {
                    let held = CStr::from_bytes_until_nul(bytes.get(from..)?).ok()?;
                    let zero = from + held.count_bytes();
                    if bytes.get(zero + 1) != Some(&Self::PAST) {
                        return Some(zero + 1);
                    }
                    from = zero + 2;
                }
            }
            _ => None,
        }
    }

    // The part written at a place of some bytes, and the place after it.
    fn read(bytes: &'k [u8], at: usize) -> Result<(Self, usize), KeyBytesError> {
        let not_a_part = KeyBytesError::new(at);
        let end = Self::end(bytes, at).ok_or(not_a_part)?;

        if let Some((&Self::NUMBER, number)) = bytes[at..end].split_first() {
            let number = number.iter().fold(0, |number, byte| number << 8 | u64::from(*byte));
            return Ok((Self::Number(number), end));
        }

        // Its text is borrowed where it holds no zero byte.
        let held = &bytes[at + 1..end - 1];
        if !held.contains(&0) {
            let text = str::from_utf8(held).map_err(|_| not_a_part)?;
            return Ok((Self::Text(Cow::Borrowed(text)), end));
        }

        let mut text = Vec::with_capacity(held.len());
        for (place, piece) in held.split(|byte| *byte == 0).enumerate() {
            match place {
                0 => text.extend_from_slice(piece),
                _ => {
                    text.push(0);
                    text.extend_from_slice(&piece[1..]);
                }
            }
        }
        let text = String::from_utf8(text).map_err(|_| not_a_part)?;
        Ok((Self::Text(Cow::Owned(text)), end))
    }

    // Every part from a place to the last byte.
    fn read_all(bytes: &'k [u8], mut at: usize) -> Result<Vec<Self>, KeyBytesError> {
        let mut parts = Vec::new();
        while at < bytes.len() {
            let (part, after) = Self::read(bytes, at)?;
            parts.push(part);
            at = after;
        }

        Ok(parts)
    }

    // The parts of bytes that were read before, or that parts were written as.
    fn written(bytes: &'k [u8], at: usize) -> Vec<Self> {
        let Ok(parts) = Self::read_all(bytes, at) else {
            unreachable!("bytes written as parts read back as them");
        };
        parts
    }

    // The part as a canonical device names a member by it: a text as it is, a number in decimal.
    pub fn name(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.to_string(),
        }
    }
}

// Where one body is kept: its table and the parts that name it there, composed by the entity it holds. It is held as a store holds it, so two keys are told apart by one comparison of bytes, and a part is read where one is asked. A copy shares the bytes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    bytes: Arc<[u8]>,
    table: Table,
}

// Printed by its parts, which its bytes do not tell a reader.
impl fmt::Debug for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Key").field(&self.table).field(&self.parts()).finish()
    }
}

impl Key {
    pub fn new(table: Table, parts: &[KeyPart<'_>]) -> Self {
        Self {
            bytes: KeyPart::write_all(&[table.number()], parts).into(),
            table,
        }
    }

    // A key from the bytes a store hands back. Only what `bytes` writes is one, since no host builds a key.
    pub fn read(bytes: &[u8]) -> Result<Self, KeyBytesError> {
        let numbered = bytes.first().and_then(|number| Table::numbered(*number));
        let table = numbered.ok_or(KeyBytesError::new(0))?;

        let mut at = 1;
        while at < bytes.len() {
            (_, at) = KeyPart::read(bytes, at)?;
        }

        Ok(Self {
            bytes: bytes.into(),
            table,
        })
    }

    pub fn table(&self) -> Table {
        self.table
    }

    pub fn parts(&self) -> Vec<KeyPart<'_>> {
        KeyPart::written(&self.bytes, 1)
    }

    fn part(&self, part: usize) -> Option<KeyPart<'_>> {
        let mut at = 1;
        for _ in 0..part {
            at = KeyPart::end(&self.bytes, at)?;
        }

        KeyPart::read(&self.bytes, at).ok().map(|(part, _)| part)
    }

    // The key as a store holds and orders it: its table's number, then each part. The order of two keys is the order of their bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    // Held against its table: each part what the table's keys hold in its place, and no part after the last. No body is read under a key that fails here.
    pub fn judge(&self) -> Result<(), KeyError> {
        let parts = self.parts();
        let kinds = self.table.key_parts();
        for (part, kind) in kinds.iter().enumerate() {
            if !parts.get(part).is_some_and(|held| kind.holds(held)) {
                return Err(KeyError::new(self.table, part, kind.names()));
            }
        }

        let past_the_last = kinds.len();
        if parts.len() > past_the_last {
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
        let named = self.parts().into_iter().skip(1);
        let parts = [KeyPart::text(handle.as_str())].into_iter().chain(named);
        Self::new(self.table, &parts.collect::<Vec<KeyPart<'_>>>())
    }

    // How many parts two keys begin alike with: the place of the first in which they differ.
    pub fn shared_parts(&self, other: &Self) -> usize {
        let parts = self.parts().into_iter().zip(other.parts());
        parts.take_while(|(one, another)| one == another).count()
    }

    pub fn text(&self, part: usize, names: &'static str) -> Result<Cow<'_, str>, KeyError> {
        match self.part(part) {
            Some(KeyPart::Text(text)) => Ok(text),
            Some(KeyPart::Number(_)) | None => Err(KeyError::new(self.table, part, names)),
        }
    }

    pub fn number(&self, part: usize, names: &'static str) -> Result<u64, KeyError> {
        match self.part(part) {
            Some(KeyPart::Number(number)) => Ok(number),
            Some(KeyPart::Text(_)) | None => Err(KeyError::new(self.table, part, names)),
        }
    }

    // The handle every key of a replica's body begins with.
    pub fn handle(&self) -> Result<Handle, KeyError> {
        let text = self.text(0, PartKind::Handle.names())?;
        let created_as = ReplicaId::new(&text)
            .map_err(|_| KeyError::new(self.table, 0, PartKind::Handle.names()))?;
        Ok(Handle::new(&created_as))
    }

    pub fn scope(&self, part: usize) -> Result<ScopeRef, KeyError> {
        let names = PartKind::Scope.names();
        let text = self.text(part, names)?;
        ScopeRef::new(&text).map_err(|_| KeyError::new(self.table, part, names))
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
    pub fn parts(&self) -> [KeyPart<'_>; 3] {
        [
            KeyPart::text(self.handle.as_str()),
            KeyPart::scope(&self.scope),
            KeyPart::Number(self.generation),
        ]
    }
}

// One way a body is looked for besides its key, held as its parts are written. Each kind begins with its own name, so no two kinds share a range.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SearchKey(Vec<u8>);

// Printed by its parts, which its bytes do not tell a reader.
impl fmt::Debug for SearchKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("SearchKey").field(&self.parts()).finish()
    }
}

impl SearchKey {
    fn new(kind: &str, parts: &[KeyPart<'_>]) -> Self {
        let kind = KeyPart::write_all(&[], &[KeyPart::text(kind)]);
        Self(KeyPart::write_all(&kind, parts))
    }

    pub fn then(mut self, part: KeyPart<'_>) -> Self {
        part.write(&mut self.0);
        self
    }

    // What the places of one list begin with: an order field of a type, in a row set.
    pub fn list(row_set: &RowSet, type_name: &str, field: &str) -> Self {
        let list = Self::new("place", &row_set.parts());
        list.then(KeyPart::text(type_name)).then(KeyPart::text(field))
    }

    // A record's place in a list. Members with equal keys keep the order of their own keys, which is the rows'.
    pub fn place(row_set: &RowSet, type_name: &str, field: &str, key: &OrderKey) -> Self {
        Self::list(row_set, type_name, field).then(KeyPart::text(key.as_str()))
    }

    // What the places the queue writes in one list begin with: an order field of a type, in the scope an entry writes.
    pub fn queued_list(handle: &Handle, scope: &ScopeRef, type_name: &str, field: &str) -> Self {
        Self::new(
            "placed",
            &[
                KeyPart::text(handle.as_str()),
                KeyPart::scope(scope),
                KeyPart::text(type_name),
                KeyPart::text(field),
            ],
        )
    }

    pub fn queued_place(
        handle: &Handle,
        scope: &ScopeRef,
        type_name: &str,
        field: &str,
        key: &OrderKey,
    ) -> Self {
        let list = Self::queued_list(handle, scope, type_name, field);
        list.then(KeyPart::text(key.as_str()))
    }

    // The children of one type that name a parent.
    pub fn parent(row_set: &RowSet, child_type: &str, parent: &RecordId) -> Self {
        let children = Self::new("parent", &row_set.parts());
        children.then(KeyPart::text(child_type)).then(KeyPart::id(parent))
    }

    // What the keys of the records of one type that the queue draws begin with, which then name each by its id and the scope it lives in. The word is the first form's for all that an entry touches, so a store of that form moves only the keys of what an entry refers to.
    pub fn drawing_type(handle: &Handle, type_name: &str) -> Self {
        Self::new("touched", &[handle.as_str(), type_name].map(KeyPart::text))
    }

    pub fn drawing(handle: &Handle, type_name: &str, id: &RecordId) -> Self {
        Self::drawing_type(handle, type_name).then(KeyPart::id(id))
    }

    // A record an entry draws, by a delta of its own that it wrote or predicted, and last the scope that record lives in.
    pub fn drawn(handle: &Handle, type_name: &str, id: &RecordId, scope: &ScopeRef) -> Self {
        Self::drawing(handle, type_name, id).then(KeyPart::scope(scope))
    }

    // The same of the records that the queue only refers to.
    pub fn referring_type(handle: &Handle, type_name: &str) -> Self {
        Self::new("referred", &[handle.as_str(), type_name].map(KeyPart::text))
    }

    pub fn referring(handle: &Handle, type_name: &str, id: &RecordId) -> Self {
        Self::referring_type(handle, type_name).then(KeyPart::id(id))
    }

    // A record an entry touches and does not draw: one that a value of it, a guard, an argument or a bound target names.
    pub fn referred(handle: &Handle, type_name: &str, id: &RecordId, scope: &ScopeRef) -> Self {
        Self::referring(handle, type_name, id).then(KeyPart::scope(scope))
    }

    // A scope an entry writes, whether or not its writing names a record there.
    pub fn written(handle: &Handle, scope: &ScopeRef) -> Self {
        let handle = KeyPart::text(handle.as_str());
        Self::new("written", &[handle, KeyPart::scope(scope)])
    }

    // What the standings of one state begin with, which then order as they were committed.
    pub fn state(handle: &Handle, state: &str) -> Self {
        Self::new("standing", &[handle.as_str(), state].map(KeyPart::text))
    }

    pub fn standing(handle: &Handle, state: &str, commit_order: u64) -> Self {
        Self::state(handle, state).then(KeyPart::Number(commit_order))
    }

    // What a replica's holds begin with, which then order by their deadlines.
    pub fn holds(handle: &Handle) -> Self {
        Self::new("due", &[KeyPart::text(handle.as_str())])
    }

    pub fn due(handle: &Handle, release_at: u64) -> Self {
        Self::holds(handle).then(KeyPart::Number(release_at))
    }

    // What the positions of a replica's notices begin with, which then order as the notices were written.
    pub fn positions(handle: &Handle) -> Self {
        Self::new("position", &[KeyPart::text(handle.as_str())])
    }

    pub fn position(handle: &Handle, position: u64) -> Self {
        Self::positions(handle).then(KeyPart::Number(position))
    }

    // The device rows of one kind, which is the name their product declares them under: a pattern of keys is no range of them.
    pub fn kind(handle: &Handle, product: &str, kind: &str) -> Self {
        Self::new("kind", &[handle.as_str(), product, kind].map(KeyPart::text))
    }

    // A gesture id a body holds, without the handle: an id is taken on the device, whichever replica holds it.
    pub fn gesture(gesture: &GestureId) -> Self {
        Self::new("gesture", &[KeyPart::text(gesture.as_str())])
    }

    // A record a journaled act read before it wrote: the scope it was read in, then the record.
    pub fn preimage(handle: &Handle, scope: &ScopeRef, type_name: &str, id: &RecordId) -> Self {
        let read_in = Self::new(
            "preimage",
            &[KeyPart::text(handle.as_str()), KeyPart::scope(scope)],
        );
        read_in.then(KeyPart::text(type_name)).then(KeyPart::id(id))
    }

    pub fn parts(&self) -> Vec<KeyPart<'_>> {
        KeyPart::written(&self.0, 0)
    }

    // The search key as a store's index holds and orders it, under the number of the table whose record it finds.
    pub fn bytes(&self, table: Table) -> Vec<u8> {
        [&[table.number()], self.0.as_slice()].concat()
    }

    // A search key from the bytes a table's index hands back with a record it met there. Bytes under another table's number are no search key of this one.
    pub fn read(table: Table, bytes: &[u8]) -> Result<Self, KeyBytesError> {
        if bytes.first() != Some(&table.number()) {
            return Err(KeyBytesError::new(0));
        }

        KeyPart::read_all(bytes, 1)?;
        Ok(Self(bytes[1..].to_vec()))
    }
}

// A run of keys or of search keys: each that begins with `within`, its next parts after `after` and up to `through`. It is held as the least bytes one of them may have and the least that order past them all, which both begin with `within`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Range {
    within: usize,
    lower: Vec<u8>,
    upper: Vec<u8>,
}

// Printed by its parts, which its bytes do not tell a reader.
impl fmt::Debug for Range {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut printed = formatter.debug_struct("Range");
        printed.field("within", &self.within());
        printed.field("after", &self.after()).field("through", &self.through());
        printed.finish()
    }
}

impl Range {
    pub fn new(within: &[KeyPart<'_>]) -> Self {
        Self::beginning(KeyPart::write_all(&[], within))
    }

    // Every search key that begins with another.
    pub fn search_keys(within: SearchKey) -> Self {
        Self::beginning(within.0)
    }

    fn beginning(within: Vec<u8>) -> Self {
        Self {
            within: within.len(),
            upper: [within.as_slice(), &[KeyPart::PAST]].concat(),
            lower: within,
        }
    }

    // Past `after`, the least bytes order past every key it begins.
    pub fn with_after(mut self, after: &[KeyPart<'_>]) -> Self {
        self.lower.truncate(self.within);
        self.lower = KeyPart::write_all(&self.lower, after);
        self.lower.push(KeyPart::PAST);
        self
    }

    pub fn with_through(mut self, through: &[KeyPart<'_>]) -> Self {
        self.upper.truncate(self.within);
        self.upper = KeyPart::write_all(&self.upper, through);
        self.upper.push(KeyPart::PAST);
        self
    }

    // The run narrowed to the keys whose next part is a text that goes on from another: past that one, and through the same with the greatest character behind it. It leaves out a text that goes on with that character, which no id and no scope does.
    pub fn with_text_beginning(self, beginning: &str) -> Self {
        let greatest = format!("{beginning}\u{10FFFF}");
        let past = self.with_after(&[KeyPart::text(beginning)]);
        past.with_through(&[KeyPart::text(&greatest)])
    }

    // The run narrowed to the keys whose next part is the id of a string that begins with a text, which is how that id's canonical form opens.
    pub fn with_id_beginning(self, beginning: &str) -> Self {
        let whole = RecordId::named(beginning);
        let canonical = whole.canonical().as_str();
        let opening = canonical.strip_suffix('"').unwrap_or(canonical);

        self.with_text_beginning(opening)
    }

    pub fn within(&self) -> Vec<KeyPart<'_>> {
        KeyPart::written(&self.lower[..self.within], 0)
    }

    pub fn after(&self) -> Option<Vec<KeyPart<'_>>> {
        if self.lower.len() == self.within {
            return None;
        }

        let past = self.lower.len() - 1;
        Some(KeyPart::written(&self.lower[..past], self.within))
    }

    // None where it ends with the last key that begins with `within`.
    pub fn through(&self) -> Option<Vec<KeyPart<'_>>> {
        let past = self.upper.len() - 1;
        let through = KeyPart::written(&self.upper[..past], self.within);
        Some(through).filter(|through| !through.is_empty())
    }

    pub fn holds(&self, key: &Key) -> bool {
        self.is_between(&key.bytes[1..])
    }

    pub fn meets(&self, search_key: &SearchKey) -> bool {
        self.is_between(&search_key.0)
    }

    fn is_between(&self, parts: &[u8]) -> bool {
        *self.lower <= *parts && *parts < *self.upper
    }

    // The least bytes a key of the range may have, among a table's keys or its search keys.
    pub fn lower(&self, table: Table) -> Vec<u8> {
        [&[table.number()], self.lower.as_slice()].concat()
    }

    // The bytes every key of the range orders below, and no other key that orders at or above `lower`.
    pub fn upper(&self, table: Table) -> Vec<u8> {
        [&[table.number()], self.upper.as_slice()].concat()
    }
}

#[cfg(test)]
mod tests {
    use std::iter;

    use super::*;

    // Parts chosen to break an order of bytes: an empty text, texts that begin one another, zero bytes, the ends of each UTF-8 length.
    fn breaking_parts() -> Vec<KeyPart<'static>> {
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
        let lists: Vec<Vec<KeyPart<'_>>> =
            iter::once(Vec::new()).chain(of_one).chain(of_two).collect();

        let tables = [Table::DeviceRow, Table::ReversibleAct];
        let keys =
            tables.iter().flat_map(|table| lists.iter().map(move |parts| Key::new(*table, parts)));
        keys.collect()
    }

    #[test]
    fn a_key_is_its_tables_number_and_each_part_under_its_kind_and_reads_back_as_itself() {
        let parts = [
            KeyPart::text("rp"),
            KeyPart::text(""),
            KeyPart::Number(258),
            KeyPart::text("a\0b"),
        ];
        let key = Key::new(Table::DeviceRow, &parts);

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
        assert_eq!(key.parts(), parts);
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
                let begins =
                    key.table() == other.table() && other.parts().starts_with(&key.parts());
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
        let as_a_key = Key::new(Table::Notice, &gesture.parts());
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
        let bounds: Vec<Option<Vec<KeyPart<'_>>>> = iter::once(None)
            .chain(iter::once(Some(Vec::new())))
            .chain(parts.iter().map(|part| Some(vec![part.clone()])))
            .collect();

        let mut ranges = 0;
        let mut held_otherwise = Vec::new();
        for within in &withins {
            for after in &bounds {
                for through in &bounds {
                    let range = Range::new(within);
                    let range = match after {
                        Some(after) => range.with_after(after),
                        None => range,
                    };
                    let range = match through {
                        Some(through) => range.with_through(through),
                        None => range,
                    };
                    ranges += 1;

                    // What a range holds, by the parts and not by their bytes.
                    let is_held = |parts: &[KeyPart<'_>]| {
                        let Some(rest) = parts.strip_prefix(within.as_slice()) else {
                            return false;
                        };
                        let leading =
                            |bound: &[KeyPart<'_>]| rest[..rest.len().min(bound.len())].to_vec();

                        let past_after = after.as_ref().is_none_or(|after| leading(after) > *after);
                        let up_to_through =
                            through.as_ref().is_none_or(|through| leading(through) <= *through);
                        past_after && up_to_through
                    };

                    let lower = range.lower(table);
                    let upper = range.upper(table);
                    for (key, bytes) in keys.iter().zip(&written) {
                        let held = key.table() == table && is_held(&key.parts());
                        let between = *lower <= **bytes && **bytes < *upper;
                        if held != between || is_held(&key.parts()) != range.holds(key) {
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
            let written = Key::new(key.table(), &key.parts());
            written.bytes() != text.as_slice() || written != *key
        });

        assert_eq!(written_otherwise.count(), 0);
        assert_eq!((texts.len(), read.len()), (37_449, 144));
    }
}
