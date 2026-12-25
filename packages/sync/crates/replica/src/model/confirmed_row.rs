use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::RecordId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::row::Row;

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

// A confirmed row in its row set. It is replaced whole and never joined; a row no view shows is kept all the same.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedRow {
    row_set: RowSet,
    kept: Kept,
}

impl ConfirmedRow {
    pub fn key(row_set: &RowSet, type_name: &str, id: &RecordId) -> Key {
        let record = [KeyPart::text(type_name), KeyPart::id(id)];
        Key::new(
            Table::ConfirmedRow,
            [row_set.parts().as_slice(), &record].concat(),
        )
    }

    // A row a page, a frame or a body carries, in the row set it belongs to.
    pub fn new(row_set: RowSet, registry: &Registry, row: &Json) -> Result<Self, BodyError> {
        let refused = |error| BodyError::record(Table::ConfirmedRow, error);
        let not_a = |member, expected| {
            BodyError::new(Table::ConfirmedRow, BodyFault::NotA { member, expected })
        };

        let type_name = row.get("t").and_then(Json::as_str);
        let type_name = type_name.ok_or_else(|| not_a("t", "a type's name"))?;
        if registry.type_decl(type_name).is_some() {
            let kept = Kept::Read(Row::decode(registry, row).map_err(refused)?);
            return Ok(Self { row_set, kept });
        }

        let id = row.get("id").and_then(|id| RecordId::new(id).ok());
        let life = row.get("life").and_then(Json::as_array).and_then(<[Json]>::first);
        let kept = Kept::Unread {
            type_name: type_name.into(),
            id: id.ok_or_else(|| not_a("id", "a record id"))?,
            alive: life.is_none_or(|state| state.as_str() == Some("alive")),
            row: row.clone(),
        };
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
