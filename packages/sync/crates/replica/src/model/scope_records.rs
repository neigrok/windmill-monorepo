use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, BodyFault};
use crate::store::batch::{Stored, StoredRecord};
use crate::store::body::{Body, Members};
use crate::store::key::{Handle, Key, KeyPart, Table};

// A derived id that is spent in a scope: the birth it had, and the seq of the dead row it came from, if one was kept.
#[derive(Clone, Debug, PartialEq)]
pub struct SpentId {
    handle: Handle,
    scope: ScopeRef,
    type_name: Box<str>,
    id: RecordId,
    born: Stamp,
    seq: Option<u64>,
}

impl SpentId {
    pub fn key(handle: &Handle, scope: &ScopeRef, type_name: &str, id: &RecordId) -> Key {
        let scope = scope.to_string();
        let parts = [handle.as_str(), &scope, type_name].map(KeyPart::text);
        Key::new(
            Table::SpentId,
            [parts.as_slice(), &[KeyPart::id(id)]].concat(),
        )
    }

    pub fn decode(body: &Body) -> Result<Self, BodyError> {
        Self::new(body.key().handle()?, body.key().scope(1)?, &body.json()?)
    }

    // A spent id of a scope, from the law's form of it, which is its body.
    pub fn new(handle: Handle, scope: ScopeRef, spent: &Json) -> Result<Self, BodyError> {
        let members = Members::new(
            Table::SpentId,
            "spent id",
            spent,
            &["t", "id", "born", "seq"],
        )?;

        let id = RecordId::new(members.required("id")?);
        let born = Stamp::decode(members.required("born")?);

        Ok(Self {
            handle,
            scope,
            type_name: members.text("t")?.into(),
            id: id.map_err(|_| members.not_a("id", "a record id"))?,
            born: born.map_err(|_| members.not_a("born", "a stamp"))?,
            seq: members.optional_count("seq")?,
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn canonical(&self) -> Canonical {
        let spent = ObjectBuilder::new()
            .str("t", &self.type_name)
            .json("id", self.id.to_json())
            .json("born", self.born.to_json());
        let spent = match self.seq {
            Some(seq) => spent.count("seq", seq),
            None => spent,
        };
        Canonical::new(&spent.object())
    }
}

impl Stored for SpentId {
    fn stored(&self) -> Vec<StoredRecord> {
        let key = Self::key(&self.handle, &self.scope, &self.type_name, &self.id);
        vec![StoredRecord::new(
            Body::new(key, self.canonical()),
            Vec::new(),
        )]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownKind {
    Gone,
    NotFound,
}

impl KnownKind {
    pub const ALL: [Self; 2] = [Self::Gone, Self::NotFound];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gone => "gone",
            Self::NotFound => "not-found",
        }
    }
}

// A tree or overlay scope a replica learned is gone or not found, which a commit to it is refused by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownScope {
    handle: Handle,
    scope: ScopeRef,
    kind: KnownKind,
}

impl KnownScope {
    pub fn key(handle: &Handle, scope: &ScopeRef) -> Key {
        let parts = [handle.as_str(), &scope.to_string()].map(KeyPart::text);
        Key::new(Table::KnownScope, parts.to_vec())
    }

    pub fn decode(body: &Body) -> Result<Self, BodyError> {
        Self::new(body.key().handle()?, body.key().scope(1)?, &body.json()?)
    }

    // What a replica learned of a scope, from the law's name for it, which is its body.
    pub fn new(handle: Handle, scope: ScopeRef, kind: &Json) -> Result<Self, BodyError> {
        let named = |known: &KnownKind| kind.as_str() == Some(known.name());
        let Some(kind) = KnownKind::ALL.into_iter().find(named) else {
            let expected = "gone or not-found";
            let member = "kind";
            return Err(BodyError::new(
                Table::KnownScope,
                BodyFault::NotA { member, expected },
            ));
        };

        Ok(Self {
            handle,
            scope,
            kind,
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn canonical(&self) -> Canonical {
        Canonical::new(&Json::String(self.kind.name().into()))
    }
}

impl Stored for KnownScope {
    fn stored(&self) -> Vec<StoredRecord> {
        let body = Body::new(Self::key(&self.handle, &self.scope), self.canonical());
        vec![StoredRecord::new(body, Vec::new())]
    }
}
