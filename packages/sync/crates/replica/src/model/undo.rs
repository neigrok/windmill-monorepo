use std::collections::{BTreeSet, HashMap};

use sync_core::id::{ProductName, ScopeRef};
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::record::Register;
use sync_core::stamp::Stamp;
use sync_core::versions::{Slot, Version};

use crate::errors::BodyError;
use crate::model::outbox_entry::LocalId;
use crate::model::references::RecordName;
use crate::store::body::Members;
use crate::store::key::Table;

// A record of a scope, as an Undo names one: `{scope, t, id}`. The engine's API carries the shape, so no other member is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordAddress {
    scope: ScopeRef,
    name: RecordName,
}

impl RecordAddress {
    pub fn decode(table: Table, address: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "record", address, &["scope", "t", "id"])?;

        Self::named(&members)
    }

    // The record that the members of an object name: an address's own, or a target's beside its slot.
    pub fn named(members: &Members<'_>) -> Result<Self, BodyError> {
        Ok(Self {
            scope: members.scope("scope")?,
            name: RecordName::new(members.text("t")?, members.id("id")?),
        })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    pub fn names(&self, scope: &ScopeRef, name: &RecordName) -> bool {
        self.scope == *scope && self.name == *name
    }

    // The members that name the record, to which a target adds its slot.
    pub fn members(&self) -> ObjectBuilder {
        ObjectBuilder::new()
            .str("scope", &self.scope.to_string())
            .str("t", self.name.type_name())
            .json("id", self.name.id().to_json())
    }

    pub fn to_json(&self) -> Json {
        self.members().object()
    }
}

// The records of each scope that a replica's own writes reach the server before: what an act of another replica never read.
#[derive(Debug, Default)]
pub struct WrittenRecords(HashMap<ScopeRef, BTreeSet<RecordName>>);

impl WrittenRecords {
    pub fn with_record(mut self, scope: &ScopeRef, name: RecordName) -> Self {
        self.0.entry(scope.clone()).or_default().insert(name);
        self
    }

    pub fn holds(&self, record: &RecordAddress) -> bool {
        self.0.get(&record.scope).is_some_and(|names| names.contains(&record.name))
    }
}

// One slot of a record of a scope: `{scope, t, id, slot}`, its slot as a receipt encodes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    record: RecordAddress,
    slot: Slot,
}

impl Target {
    pub fn decode(table: Table, target: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "target", target, &["scope", "t", "id", "slot"])?;
        let slot = Slot::parse(members.required("slot")?);

        Ok(Self {
            record: RecordAddress::named(&members)?,
            slot: slot.ok_or_else(|| members.not_a("slot", "a slot"))?,
        })
    }

    pub fn record(&self) -> &RecordAddress {
        &self.record
    }

    pub fn slot(&self) -> &Slot {
        &self.slot
    }

    pub fn to_json(&self) -> Json {
        self.record.members().json("slot", self.slot.to_json()).object()
    }
}

// A record as a view read it, kept for a revival to draw: its birth, its field registers and its texts, never its life.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptRecord {
    born: Option<Stamp>,
    registers: Option<Object>,
    texts: Option<Object>,
}

impl KeptRecord {
    pub fn decode(table: Table, record: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "record", record, &["born", "f", "x"])?;
        let born = match members.get("born") {
            Some(born) => Some(Stamp::decode(born).map_err(|_| members.not_a("born", "a stamp"))?),
            None => None,
        };

        let registers = members.optional_object("f")?;
        let held = registers.into_iter().flat_map(|registers| registers.members());
        if held.clone().any(|(_, register)| Register::decode(register).is_err()) {
            return Err(members.not_a("f", "registers by field"));
        }

        let texts = members.optional_object("x")?;
        let held = texts.into_iter().flat_map(|texts| texts.members());
        if held.clone().any(|(_, text)| text.as_str().is_none()) {
            return Err(members.not_a("x", "texts by field"));
        }

        Ok(Self {
            born,
            registers: registers.cloned(),
            texts: texts.cloned(),
        })
    }

    pub fn to_json(&self) -> Json {
        let mut record = ObjectBuilder::new();
        if let Some(born) = &self.born {
            record = record.json("born", born.to_json());
        }
        if let Some(registers) = &self.registers {
            record = record.json("f", Json::Object(registers.clone()));
        }
        if let Some(texts) = &self.texts {
            record = record.json("x", Json::Object(texts.clone()));
        }

        record.object()
    }
}

// The client values a record is created with, or created again: a value for each field, and a text for each text.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    fields: Option<Object>,
    texts: Option<Object>,
}

impl Values {
    pub fn decode(table: Table, values: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "values", values, &["f", "x"])?;

        let texts = members.optional_object("x")?;
        let held = texts.into_iter().flat_map(|texts| texts.members());
        if held.clone().any(|(_, text)| text.as_str().is_none()) {
            return Err(members.not_a("x", "texts by field"));
        }

        Ok(Self {
            fields: members.optional_object("f")?.cloned(),
            texts: texts.cloned(),
        })
    }

    pub fn to_json(&self) -> Json {
        let mut values = ObjectBuilder::new();
        if let Some(fields) = &self.fields {
            values = values.json("f", Json::Object(fields.clone()));
        }
        if let Some(texts) = &self.texts {
            values = values.json("x", Json::Object(texts.clone()));
        }

        values.object()
    }
}

// Where the value a cancellation left in a register came from, so that its Redo expects the register still there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionReference {
    Accepted {
        epoch: Option<Box<str>>,
        version: Version,
    },
    Pending {
        local_id: LocalId,
        target: Target,
    },
    Unbound,
    FieldAbsent {
        epoch: Option<Box<str>>,
        record_birth: Option<Box<VersionReference>>,
    },
}

impl VersionReference {
    // The reference once the epoch its replica held is told: one taken before any belongs to that one.
    pub fn bound_to(self, held: Option<&str>) -> Self {
        match self {
            Self::Accepted { epoch, version } => Self::Accepted {
                epoch: epoch.or_else(|| held.map(Box::from)),
                version,
            },
            Self::FieldAbsent {
                epoch,
                record_birth,
            } => Self::FieldAbsent {
                epoch: epoch.or_else(|| held.map(Box::from)),
                record_birth: record_birth.map(|birth| Box::new(birth.bound_to(held))),
            },
            reference @ (Self::Pending { .. } | Self::Unbound) => reference,
        }
    }

    // The entry it waits on: its own where it is pending, and where it is a field's absence, the one its record's birth is pending on. A journal keeps the act such an entry is a source of.
    pub fn pending(&self) -> Option<&LocalId> {
        match self {
            Self::Pending { local_id, .. } => Some(local_id),
            Self::FieldAbsent {
                record_birth: Some(birth),
                ..
            } => match &**birth {
                Self::Pending { local_id, .. } => Some(local_id),
                Self::Accepted { .. } | Self::Unbound | Self::FieldAbsent { .. } => None,
            },
            Self::Accepted { .. }
            | Self::Unbound
            | Self::FieldAbsent {
                record_birth: None, ..
            } => None,
        }
    }

    pub fn decode(table: Table, reference: &Json) -> Result<Self, BodyError> {
        let members = |names: &[&str]| Members::new(table, "reference", reference, names);

        match reference.get("kind").and_then(Json::as_str) {
            Some("accepted") => {
                let members = members(&["kind", "epoch", "version"])?;
                let version = Version::parse(members.required("version")?);

                Ok(Self::Accepted {
                    epoch: members.nullable_text("epoch")?.map(Box::from),
                    version: version
                        .ok_or_else(|| members.not_a("version", "a stamp or a text's revision"))?,
                })
            }
            Some("pending") => {
                let members = members(&["kind", "localId", "target"])?;
                let local_id = LocalId::parse(members.text("localId")?);

                Ok(Self::Pending {
                    local_id: local_id.ok_or_else(|| members.not_a("localId", "a local id"))?,
                    target: Target::decode(table, members.required("target")?)?,
                })
            }
            Some("unbound") => members(&["kind"]).map(|_| Self::Unbound),
            Some("fieldAbsent") => {
                let members = members(&["kind", "epoch", "recordBirth"])?;
                let record_birth = match members.nullable("recordBirth")? {
                    Some(birth) => Some(Box::new(Self::decode(table, birth)?)),
                    None => None,
                };

                Ok(Self::FieldAbsent {
                    epoch: members.nullable_text("epoch")?.map(Box::from),
                    record_birth,
                })
            }
            Some(_) | None => Err(BodyError::kind(
                table,
                "accepted, pending, unbound or fieldAbsent",
            )),
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Accepted { epoch, version } => ObjectBuilder::new()
                .str("kind", "accepted")
                .str_or_null("epoch", epoch.as_deref())
                .json("version", version.to_json())
                .object(),
            Self::Pending { local_id, target } => ObjectBuilder::new()
                .str("kind", "pending")
                .str("localId", &local_id.text())
                .json("target", target.to_json())
                .object(),
            Self::Unbound => ObjectBuilder::new().str("kind", "unbound").object(),
            Self::FieldAbsent {
                epoch,
                record_birth,
            } => {
                let record_birth =
                    record_birth.as_ref().map_or(Json::Null, |birth| birth.to_json());
                ObjectBuilder::new()
                    .str("kind", "fieldAbsent")
                    .str_or_null("epoch", epoch.as_deref())
                    .json("recordBirth", record_birth)
                    .object()
            }
        }
    }
}

// The reference of a record that was wholly absent, in the epoch it was absent in: `{kind: 'recordAbsent', epoch}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordAbsent(Option<Box<str>>);

impl RecordAbsent {
    pub fn decode(table: Table, reference: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "reference", reference, &["kind", "epoch"])?;
        if members.text("kind")? != "recordAbsent" {
            return Err(BodyError::kind(table, "recordAbsent"));
        }

        Ok(Self(members.nullable_text("epoch")?.map(Box::from)))
    }

    pub fn bound_to(self, held: Option<&str>) -> Self {
        Self(self.0.or_else(|| held.map(Box::from)))
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .str("kind", "recordAbsent")
            .str_or_null("epoch", self.0.as_deref())
            .object()
    }
}

// What a product's inverse command is given proof of: the fields its act owns, and the records and scopes it created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceSelection {
    owned_fields: Vec<Target>,
    unchanged_created_records: Vec<RecordAddress>,
    unchanged_created_scopes: Vec<ScopeRef>,
}

impl EvidenceSelection {
    const MEMBERS: [&str; 3] = [
        "ownedFields",
        "unchangedCreatedRecords",
        "unchangedCreatedScopes",
    ];

    pub fn decode(table: Table, evidence: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "evidence", evidence, &Self::MEMBERS)?;

        let owned_fields = members.items("ownedFields")?;
        let owned_fields = owned_fields.iter().map(|target| Target::decode(table, target));
        let records = members.items("unchangedCreatedRecords")?;
        let records = records.iter().map(|record| RecordAddress::decode(table, record));
        let scopes = members.items("unchangedCreatedScopes")?;
        let scopes = scopes.iter().map(|scope| ScopeRef::new(scope.as_str()?).ok());
        let scopes: Option<Vec<ScopeRef>> = scopes.collect();

        Ok(Self {
            owned_fields: owned_fields.collect::<Result<Vec<Target>, BodyError>>()?,
            unchanged_created_records: records
                .collect::<Result<Vec<RecordAddress>, BodyError>>()?,
            unchanged_created_scopes: scopes
                .ok_or_else(|| members.not_a("unchangedCreatedScopes", "a list of scopes"))?,
        })
    }

    pub fn to_json(&self) -> Json {
        let owned_fields = self.owned_fields.iter().map(Target::to_json);
        let records = self.unchanged_created_records.iter().map(RecordAddress::to_json);
        let scopes = self.unchanged_created_scopes.iter();
        let scopes = scopes.map(|scope| Json::String(scope.to_string().into()));

        ObjectBuilder::new()
            .json("ownedFields", Json::Array(owned_fields.collect()))
            .json("unchangedCreatedRecords", Json::Array(records.collect()))
            .json("unchangedCreatedScopes", Json::Array(scopes.collect()))
            .object()
    }
}

// One slot a recipe puts back, `{target, defaultValue?}`: with the value that stands for the slot unset, where the product gives one.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeTarget {
    target: Target,
    default_value: Option<Json>,
}

impl RecipeTarget {
    pub fn decode(table: Table, recipe_target: &Json) -> Result<Self, BodyError> {
        let names = ["target", "defaultValue"];
        let members = Members::new(table, "a recipe's target", recipe_target, &names)?;

        Ok(Self {
            target: Target::decode(table, members.required("target")?)?,
            default_value: members.get("defaultValue").cloned(),
        })
    }

    pub fn to_json(&self) -> Json {
        let named = ObjectBuilder::new().json("target", self.target.to_json());
        match &self.default_value {
            Some(value) => named.json("defaultValue", value.clone()).object(),
            None => named.object(),
        }
    }
}

// What an act's Undo takes back in one segment: fields put back, a created record taken away, or the product's own inverse command.
#[derive(Clone, Debug, PartialEq)]
pub enum UndoRecipe {
    Fields {
        restore_command: Box<str>,
        targets: Vec<RecipeTarget>,
    },
    CreatedRecord {
        restore_command: Box<str>,
        record: RecordAddress,
    },
    Command {
        command: Box<str>,
        input: Json,
        evidence: EvidenceSelection,
    },
}

impl UndoRecipe {
    pub fn decode(table: Table, recipe: &Json) -> Result<Self, BodyError> {
        let members = |names: &[&str]| Members::new(table, "recipe", recipe, names);

        match recipe.get("kind").and_then(Json::as_str) {
            Some("fields") => {
                let members = members(&["kind", "restoreCommand", "targets"])?;
                let targets = members.items("targets")?;
                let targets = targets.iter().map(|target| RecipeTarget::decode(table, target));

                Ok(Self::Fields {
                    restore_command: members.text("restoreCommand")?.into(),
                    targets: targets.collect::<Result<Vec<RecipeTarget>, BodyError>>()?,
                })
            }
            Some("createdRecord") => {
                let members = members(&["kind", "restoreCommand", "record"])?;

                Ok(Self::CreatedRecord {
                    restore_command: members.text("restoreCommand")?.into(),
                    record: RecordAddress::decode(table, members.required("record")?)?,
                })
            }
            Some("command") => {
                let members = members(&["kind", "command", "input", "evidence"])?;

                Ok(Self::Command {
                    command: members.text("command")?.into(),
                    input: members.required("input")?.clone(),
                    evidence: EvidenceSelection::decode(table, members.required("evidence")?)?,
                })
            }
            Some(_) | None => Err(BodyError::kind(table, "fields, createdRecord or command")),
        }
    }

    // The recipe without the fields of records written since by whoever its act did not read; none where that leaves it nothing. A created record and a product's command stand on the act's own receipts alone.
    pub fn giving_up(self, written: &WrittenRecords) -> Option<Self> {
        match self {
            Self::Fields {
                restore_command,
                mut targets,
            } => {
                targets.retain(|recipe| !written.holds(recipe.target.record()));

                (!targets.is_empty()).then_some(Self::Fields {
                    restore_command,
                    targets,
                })
            }
            recipe @ (Self::CreatedRecord { .. } | Self::Command { .. }) => Some(recipe),
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Self::Fields {
                restore_command,
                targets,
            } => {
                let targets = targets.iter().map(RecipeTarget::to_json);
                ObjectBuilder::new()
                    .str("kind", "fields")
                    .str("restoreCommand", restore_command)
                    .json("targets", Json::Array(targets.collect()))
                    .object()
            }
            Self::CreatedRecord {
                restore_command,
                record,
            } => ObjectBuilder::new()
                .str("kind", "createdRecord")
                .str("restoreCommand", restore_command)
                .json("record", record.to_json())
                .object(),
            Self::Command {
                command,
                input,
                evidence,
            } => ObjectBuilder::new()
                .str("kind", "command")
                .str("command", command)
                .json("input", input.clone())
                .json("evidence", evidence.to_json())
                .object(),
        }
    }
}

// A device row an act wrote that its Undo takes back: as it read before the act and as the act left it, null where absent.
#[derive(Clone, Debug, PartialEq)]
pub struct JournaledRow {
    product: Box<str>,
    key: Box<str>,
    before: Json,
    written: Json,
}

impl JournaledRow {
    // The rows a record of the journal keeps under `local`, none where it keeps no such member.
    pub fn listed(members: &Members<'_>) -> Result<Option<Vec<Self>>, BodyError> {
        let Some(rows) = members.optional_items("local")? else {
            return Ok(None);
        };

        let rows = rows.iter().map(|row| {
            let members = Members::open(members.table(), "a journaled row", row)?;
            Ok(Self {
                product: members.text("product")?.into(),
                key: members.text("key")?.into(),
                before: members.required("before")?.clone(),
                written: members.required("written")?.clone(),
            })
        });
        rows.collect::<Result<Vec<Self>, BodyError>>().map(Some)
    }

    // The rows that are not a product's own.
    pub fn without_product(mut rows: Vec<Self>, product: &ProductName) -> Vec<Self> {
        rows.retain(|row| &*row.product != product.as_str());
        rows
    }

    pub fn product(&self) -> &str {
        &self.product
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    // What the row read before its act, null where it was absent: what an Undo puts back.
    pub fn before(&self) -> &Json {
        &self.before
    }

    // What its act left in the row, null where it deleted it: an Undo puts the row back only where it still reads this.
    pub fn written(&self) -> &Json {
        &self.written
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .str("product", &self.product)
            .str("key", &self.key)
            .json("before", self.before.clone())
            .json("written", self.written.clone())
            .object()
    }
}
