use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::{RecordId, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::record::Life;
use sync_core::row::Row;
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, BodyFault};
use crate::store::body::Body;
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Key, KeyPart, RowSet, SearchKey, Table};

// A row as the server gave it: read by the registry, or kept as it came under a type the registry does not declare.
#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    Read(Row),
    Unread {
        type_name: Box<str>,
        id: RecordId,
        alive: bool,
        row: Json,
    },
}

impl Kept {
    // A row as a page, a frame or a body carries it, held to the type that declares it.
    pub fn new(registry: &Registry, row: &Json) -> Result<Self, BodyError> {
        let refused = |error| BodyError::record(Table::ConfirmedRow, error);
        let not_a = |member, expected| {
            BodyError::new(Table::ConfirmedRow, BodyFault::NotA { member, expected })
        };

        let type_name = row.get("t").and_then(Json::as_str);
        let type_name = type_name.ok_or_else(|| not_a("t", "a type's name"))?;
        if registry.type_decl(type_name).is_some() {
            return Ok(Self::Read(
                Row::decode_paged(registry, row).map_err(refused)?,
            ));
        }

        let id = row.get("id").and_then(|id| RecordId::new(id).ok());
        let life = row.get("life").and_then(Json::as_array).and_then(<[Json]>::first);
        Ok(Self::Unread {
            type_name: type_name.into(),
            id: id.ok_or_else(|| not_a("id", "a record id"))?,
            alive: life.is_none_or(|state| state.as_str() == Some("alive")),
            row: row.clone(),
        })
    }
}

// A confirmed row in its row set. It is replaced whole and never joined; a row no view shows is kept all the same.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedRow {
    row_set: RowSet,
    kept: Kept,
}

impl ConfirmedRow {
    pub fn key(row_set: &RowSet, type_name: &str, id: &RecordId) -> Key {
        let [handle, scope, generation] = row_set.parts();
        let type_name = KeyPart::text(type_name);
        Key::new(
            Table::ConfirmedRow,
            &[handle, scope, generation, type_name, KeyPart::id(id)],
        )
    }

    // A row a page, a frame or a body carries, in the row set it belongs to.
    pub fn new(row_set: RowSet, registry: &Registry, row: &Json) -> Result<Self, BodyError> {
        let kept = Kept::new(registry, row)?;
        Ok(Self { row_set, kept })
    }

    pub fn row_set(&self) -> &RowSet {
        &self.row_set
    }

    pub fn kept(&self) -> &Kept {
        &self.kept
    }

    pub fn type_name(&self) -> &str {
        match &self.kept {
            Kept::Read(row) => row.type_decl().name(),
            Kept::Unread { type_name, .. } => type_name,
        }
    }

    pub fn id(&self) -> &RecordId {
        match &self.kept {
            Kept::Read(row) => row.id(),
            Kept::Unread { id, .. } => id,
        }
    }

    // The row as the registry reads it; none of a type it does not declare.
    pub fn row(&self) -> Option<&Row> {
        match &self.kept {
            Kept::Read(row) => Some(row),
            Kept::Unread { .. } => None,
        }
    }

    // Where the server's order of the scope puts the row: a row of a later one replaces it.
    pub fn seq(&self) -> Option<u64> {
        match &self.kept {
            Kept::Read(row) => Some(row.seq().get()),
            Kept::Unread { row, .. } => row.get("seq")?.as_number()?.safe_count(),
        }
    }

    pub fn is_alive(&self) -> bool {
        match &self.kept {
            Kept::Read(row) => row.record().is_alive(),
            Kept::Unread { alive, .. } => *alive,
        }
    }

    // The stamps the server gave the row, which its replica's clock goes past.
    pub fn stamps(&self) -> Vec<Stamp> {
        let Some(row) = self.row() else {
            return Vec::new();
        };

        let lattices = row.record().lattices();
        let life = lattices.life().map(Life::stamp);
        let born = lattices.born().map(|born| born.stamp());
        let registers = lattices.registers().map(|(_, register)| register.stamp());
        life.into_iter().chain(born).chain(registers).collect()
    }

    // The tree and the overlay a record of the governing type stands for; none of any other record.
    pub fn governed(&self) -> Vec<ScopeRef> {
        let governing = self.row().filter(|row| row.type_decl().governs());
        let tree = governing.and_then(|row| TreeId::new(row.id().text()?.as_ref()).ok());
        let governed = tree.map(|tree| [ScopeRef::Tree(tree.clone()), ScopeRef::Overlay(tree)]);
        governed.into_iter().flatten().collect()
    }

    // What the row adds to its scope's digest: the hash of an alive row, the registry's or not.
    pub fn hash(&self) -> Option<RowHash> {
        match &self.kept {
            Kept::Read(row) => row.page_form().hash(),
            Kept::Unread {
                alive: true, row, ..
            } => Some(RowHash::new(&Canonical::new(row))),
            Kept::Unread { alive: false, .. } => None,
        }
    }

    // The capped type the row counts under while a view shows it; a type the registry does not declare has no cap.
    pub fn counted(&self) -> Option<&str> {
        let row = self.row()?;
        let capped = row.type_decl().cap().is_some() && row.record().is_visible();
        capped.then(|| row.type_decl().name())
    }

    pub fn canonical(&self) -> Canonical {
        match &self.kept {
            Kept::Read(row) => row.full_form(),
            Kept::Unread { row, .. } => Canonical::new(row),
        }
    }
}

impl Entity for ConfirmedRow {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.row_set, self.type_name(), self.id())]
    }

    // Its row set is its key's to say, and its type and id its body's: `read` holds the key to them.
    fn decode(bodies: &Bodies<'_>, registry: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        let key = body.key();
        let generation = key.number(2, "a row set's generation")?;
        let row_set = RowSet::new(key.handle()?, key.scope(1)?, generation);

        // Almost every row is as its writer left it, and is read without a tree of its text. Any other is read by one, or refused by it.
        let type_decl = registry.type_decl(&key.text(3, "a type's name")?);
        let row = type_decl.and_then(|type_decl| Row::read(type_decl, body.bytes()));
        if let Some(row) = row {
            let kept = Kept::Read(row);
            return Ok(Self { row_set, kept });
        }

        Self::new(row_set, registry, &body.json()?)
    }
}

impl Stored for ConfirmedRow {
    // A row carries its place in each list it is in and the parent it names; one the registry does not read, neither.
    fn stored(&self) -> Vec<StoredRecord> {
        let key = Self::key(&self.row_set, self.type_name(), self.id());
        let body = Body::new(key, self.canonical());
        let Some(row) = self.row() else {
            return vec![StoredRecord::new(body, Vec::new())];
        };
        let type_decl = row.type_decl();

        let mut search_keys = Vec::new();
        for (field, key) in row.record().lattices().places() {
            search_keys.push(SearchKey::place(
                &self.row_set,
                type_decl.name(),
                field.name(),
                &key,
            ));
        }
        if let Some(parent) = row.record().parent() {
            search_keys.push(SearchKey::parent(&self.row_set, type_decl.name(), &parent));
        }

        vec![StoredRecord::new(body, search_keys)]
    }
}
