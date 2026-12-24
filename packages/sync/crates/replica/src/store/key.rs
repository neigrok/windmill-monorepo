use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::order_key::OrderKey;

use crate::errors::KeyError;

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

// One part of a key. A number orders before any text, and a text by its UTF-8 bytes, in every store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyPart {
    Number(u64),
    Text(Box<str>),
}

impl KeyPart {
    pub fn text(text: &str) -> Self {
        Self::Text(text.into())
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

// Where one body is kept: its table and the parts that name it there, composed by the entity it holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    table: Table,
    parts: Vec<KeyPart>,
}

impl Key {
    pub fn new(table: Table, parts: Vec<KeyPart>) -> Self {
        Self { table, parts }
    }

    pub fn table(&self) -> Table {
        self.table
    }

    pub fn parts(&self) -> &[KeyPart] {
        &self.parts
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

    // What the queue's keys for one record begin with, which then name each scope an entry touches it from.
    pub fn touching(handle: &Handle, type_name: &str, id: &RecordId) -> Self {
        Self(vec![
            KeyPart::text("touched"),
            KeyPart::text(handle.as_str()),
            KeyPart::text(type_name),
            KeyPart::id(id),
        ])
    }

    // A record an entry's writing names or refers to, and last the scope the entry writes it in.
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
}

// A run of keys or of search keys: each that begins with `within`, its next parts after `after` and up to `through`.
#[derive(Clone, Debug, PartialEq, Eq)]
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

    pub fn after(self, after: Vec<KeyPart>) -> Self {
        Self {
            after: Some(after),
            ..self
        }
    }

    pub fn through(self, through: Vec<KeyPart>) -> Self {
        Self {
            through: Some(through),
            ..self
        }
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
}
