use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ProductName, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::BodyError;
use crate::model::outbox_entry::LocalId;
use crate::model::undo::{
    JournaledRow, RecordAbsent, RecordAddress, Target, Values, VersionReference,
};
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, SearchKey, Table};

// One change a held cancellation took out of what is drawn, and what its Redo must find to put it back.
#[derive(Clone, Debug, PartialEq)]
pub enum RedoUnit {
    Field {
        owner_local_id: LocalId,
        target: Target,
        redo_value: Json,
        restored: VersionReference,
        restored_value: Option<Json>,
    },
    CreatedRecord {
        owner_local_id: LocalId,
        record: RecordAddress,
        redo_values: Values,
        restored: RecordAbsent,
    },
}

impl RedoUnit {
    const FIELD: [&str; 6] = [
        "kind",
        "ownerLocalId",
        "target",
        "redoValue",
        "restored",
        "restoredValue",
    ];
    const CREATED_RECORD: [&str; 5] = ["kind", "ownerLocalId", "record", "redoValues", "restored"];

    pub fn decode(unit: &Json) -> Result<Self, BodyError> {
        let table = Table::CancellationReceipt;
        let members = |names: &[&str]| Members::new(table, "a unit", unit, names);
        let owner = |members: &Members<'_>| {
            let owner = LocalId::parse(members.text("ownerLocalId")?);
            owner.ok_or_else(|| members.not_a("ownerLocalId", "a local id"))
        };

        match unit.get("kind").and_then(Json::as_str) {
            Some("field") => {
                let members = members(&Self::FIELD)?;

                Ok(Self::Field {
                    owner_local_id: owner(&members)?,
                    target: Target::decode(table, members.required("target")?)?,
                    redo_value: members.required("redoValue")?.clone(),
                    restored: VersionReference::decode(table, members.required("restored")?)?,
                    restored_value: members.get("restoredValue").cloned(),
                })
            }
            Some("createdRecord") => {
                let members = members(&Self::CREATED_RECORD)?;

                Ok(Self::CreatedRecord {
                    owner_local_id: owner(&members)?,
                    record: RecordAddress::decode(table, members.required("record")?)?,
                    redo_values: Values::decode(table, members.required("redoValues")?)?,
                    restored: RecordAbsent::decode(table, members.required("restored")?)?,
                })
            }
            Some(_) | None => Err(BodyError::kind(table, "field or createdRecord")),
        }
    }

    // The entry whose answer its Redo waits for, where what it restored is still pending. A record that was wholly absent waits on none.
    pub fn pending(&self) -> Option<&LocalId> {
        match self {
            Self::Field { restored, .. } => restored.pending(),
            Self::CreatedRecord { .. } => None,
        }
    }

    // The entry the cancellation took out whose change it is.
    pub fn owner(&self) -> &LocalId {
        match self {
            Self::Field { owner_local_id, .. } | Self::CreatedRecord { owner_local_id, .. } => {
                owner_local_id
            }
        }
    }

    // One taken before its replica held an epoch belongs to the epoch the replica then took.
    pub fn bound_to(self, held: Option<&str>) -> Self {
        match self {
            Self::Field {
                owner_local_id,
                target,
                redo_value,
                restored,
                restored_value,
            } => Self::Field {
                owner_local_id,
                target,
                redo_value,
                restored: restored.bound_to(held),
                restored_value,
            },
            Self::CreatedRecord {
                owner_local_id,
                record,
                redo_values,
                restored,
            } => Self::CreatedRecord {
                owner_local_id,
                record,
                redo_values,
                restored: restored.bound_to(held),
            },
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Field {
                owner_local_id,
                target,
                redo_value,
                restored,
                restored_value,
            } => {
                let unit = ObjectBuilder::new()
                    .str("kind", "field")
                    .str("ownerLocalId", &owner_local_id.text())
                    .json("target", target.to_json())
                    .json("redoValue", redo_value.clone())
                    .json("restored", restored.to_json());
                match restored_value {
                    Some(value) => unit.json("restoredValue", value.clone()).object(),
                    None => unit.object(),
                }
            }
            Self::CreatedRecord {
                owner_local_id,
                record,
                redo_values,
                restored,
            } => ObjectBuilder::new()
                .str("kind", "createdRecord")
                .str("ownerLocalId", &owner_local_id.text())
                .json("record", record.to_json())
                .json("redoValues", redo_values.to_json())
                .json("restored", restored.to_json())
                .object(),
        }
    }
}

// An entry a cancellation took out, in the scope it was committed in; one that ran a product command is marked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelledEntry {
    local_id: LocalId,
    origin_scope: ScopeRef,
    command: bool,
}

impl CancelledEntry {
    pub fn decode(entry: &Json) -> Result<Self, BodyError> {
        let members = Members::open(Table::CancellationReceipt, "a cancelled entry", entry)?;
        let local_id = LocalId::parse(members.text("localId")?);

        Ok(Self {
            local_id: local_id.ok_or_else(|| members.not_a("localId", "a local id"))?,
            origin_scope: members.scope("originScope")?,
            command: members.mark("command")?,
        })
    }

    pub fn to_json(&self) -> Json {
        let entry = ObjectBuilder::new()
            .str("localId", &self.local_id.text())
            .str("originScope", &self.origin_scope.to_string());
        if self.command {
            return entry.bool("command", true).object();
        }

        entry.object()
    }
}

// What the cancellation of a wholly held act took out of what is drawn, named by its inverse act's id, which a Redo restores.
#[derive(Clone, Debug, PartialEq)]
pub struct CancellationReceipt {
    handle: Handle,
    inverse_act_id: GestureId,
    cancelled_act_id: GestureId,
    retained: bool,
    local: Option<Vec<JournaledRow>>,
    entries: Vec<CancelledEntry>,
    units: Vec<RedoUnit>,
}

impl CancellationReceipt {
    const TABLE: Table = Table::CancellationReceipt;

    pub fn key(handle: &Handle, inverse_act_id: &GestureId) -> Key {
        let parts = [handle.as_str(), inverse_act_id.as_str()].map(KeyPart::text);
        Key::new(Self::TABLE, parts.to_vec())
    }

    // A receipt of a replica from the law's form of it, which is its body. A newer build's own members are passed over.
    pub fn new(handle: Handle, receipt: &Json) -> Result<Self, BodyError> {
        let members = Members::open(Self::TABLE, "cancellation", receipt)?;
        members.version(1)?;
        // The product's stack keeps a receipt until it says otherwise, and only then is the member written.
        let retained = match members.get("retained") {
            Some(Json::Bool(false)) => false,
            Some(_) => return Err(members.not_a("retained", "false, the only value it holds")),
            None => true,
        };
        let entries = members.items("sourceEntries")?.iter().map(CancelledEntry::decode);
        let units = members.items("units")?.iter().map(RedoUnit::decode);

        Ok(Self {
            handle,
            inverse_act_id: GestureId::new(members.text("inverseActId")?),
            cancelled_act_id: GestureId::new(members.text("cancelledActId")?),
            retained,
            local: JournaledRow::listed(&members)?,
            entries: entries.collect::<Result<Vec<CancelledEntry>, BodyError>>()?,
            units: units.collect::<Result<Vec<RedoUnit>, BodyError>>()?,
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    // The receipt in another replica's journal, under the id it was made with.
    pub fn moved_to(self, handle: Handle) -> Self {
        Self { handle, ..self }
    }

    pub fn inverse_act_id(&self) -> &GestureId {
        &self.inverse_act_id
    }

    // Whether the product's stack still keeps the receipt.
    pub fn retained(&self) -> bool {
        self.retained
    }

    pub fn units(&self) -> &[RedoUnit] {
        &self.units
    }

    // The receipt without what it took out of a product, once that product's work is discarded; none where no entry of it is left.
    pub fn without_product(self, registry: &Registry, product: &ProductName) -> Option<Self> {
        let mut entries = self.entries;
        entries.retain(|entry| !registry.owns(product, &entry.origin_scope));
        if entries.is_empty() {
            return None;
        }

        let mut units = self.units;
        units.retain(|unit| entries.iter().any(|entry| entry.local_id == *unit.owner()));
        let local = self.local.map(|rows| JournaledRow::without_product(rows, product));
        Some(Self {
            entries,
            units,
            local,
            ..self
        })
    }

    pub fn bound_to(self, held: Option<&str>) -> Self {
        let units = self.units.into_iter().map(|unit| unit.bound_to(held));
        Self {
            units: units.collect(),
            ..self
        }
    }

    pub fn canonical(&self) -> Canonical {
        let entries = self.entries.iter().map(CancelledEntry::to_json);
        let units = self.units.iter().map(RedoUnit::to_json);
        let mut receipt = ObjectBuilder::new()
            .count("version", 1)
            .str("inverseActId", self.inverse_act_id.as_str())
            .str("cancelledActId", self.cancelled_act_id.as_str())
            .json("sourceEntries", Json::Array(entries.collect()))
            .json("units", Json::Array(units.collect()));

        if !self.retained {
            receipt = receipt.bool("retained", false);
        }
        if let Some(local) = &self.local {
            let local = local.iter().map(JournaledRow::to_json).collect();
            receipt = receipt.json("local", Json::Array(local));
        }

        Canonical::new(&receipt.object())
    }
}

impl Entity for CancellationReceipt {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.inverse_act_id)]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        Self::new(body.key().handle()?, &body.json()?)
    }
}

impl Stored for CancellationReceipt {
    // A cancellation carries the gesture id its inverse act was given.
    fn stored(&self) -> Vec<StoredRecord> {
        let key = Self::key(&self.handle, &self.inverse_act_id);
        let body = Body::new(key, self.canonical());

        vec![StoredRecord::new(
            body,
            vec![SearchKey::gesture(&self.inverse_act_id)],
        )]
    }
}
