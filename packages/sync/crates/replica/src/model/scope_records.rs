use sync_core::declarations::identity::IdentityKind;
use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, BodyFault};
use crate::model::confirmed_row::ConfirmedRow;
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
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
        Key::new(
            Table::SpentId,
            &[
                KeyPart::text(handle.as_str()),
                KeyPart::scope(scope),
                KeyPart::text(type_name),
                KeyPart::id(id),
            ],
        )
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

    // The id a dead row of a derived type leaves spent in its scope; none of any other row.
    pub fn left_by(row: &ConfirmedRow) -> Option<Self> {
        let read = row.row()?;
        let derived = read.type_decl().identity().kind() == IdentityKind::Derived;
        let born = read.record().lattices().born().filter(|_| derived && !row.is_alive())?;

        Some(Self {
            handle: row.row_set().handle().clone(),
            scope: row.row_set().scope().clone(),
            type_name: row.type_name().into(),
            id: row.id().clone(),
            born: born.stamp(),
            seq: row.seq(),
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

    // The birth the record of that id had, which a revive of it takes.
    pub fn born(&self) -> Stamp {
        self.born
    }

    // The place of its delete among all that the scope's server took, where the dead row told it.
    pub fn seq(&self) -> Option<u64> {
        self.seq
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

impl Entity for SpentId {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(
            &self.handle,
            &self.scope,
            &self.type_name,
            &self.id,
        )]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        Self::new(body.key().handle()?, body.key().scope(1)?, &body.json()?)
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
        let parts = [KeyPart::text(handle.as_str()), KeyPart::scope(scope)];
        Key::new(Table::KnownScope, &parts)
    }

    pub fn learned(handle: Handle, scope: ScopeRef, kind: KnownKind) -> Self {
        Self {
            handle,
            scope,
            kind,
        }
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

    pub fn kind(&self) -> KnownKind {
        self.kind
    }

    pub fn canonical(&self) -> Canonical {
        Canonical::new(&Json::String(self.kind.name().into()))
    }
}

impl Entity for KnownScope {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.scope)]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        Self::new(body.key().handle()?, body.key().scope(1)?, &body.json()?)
    }
}

impl Stored for KnownScope {
    fn stored(&self) -> Vec<StoredRecord> {
        let body = Body::new(Self::key(&self.handle, &self.scope), self.canonical());
        vec![StoredRecord::new(body, Vec::new())]
    }
}
