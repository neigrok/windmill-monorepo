use std::iter;
use std::sync::Arc;

use sync_core::declarations::identity::{IdRule, Identity};
use sync_core::declarations::leaves::{Found, Leaf, LeafBase};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{Delta, TextWrite};
use sync_core::errors::{RecordError, RecordFault};
use sync_core::id::{GestureId, RecordId, ScopeRef, TypeId};
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::order_key::OrderKey;
use sync_core::record::{Born, Lattices, Life, Part, Register};
use sync_core::seq::Serial;
use sync_core::stamp::Stamp;
use sync_core::versions::{Slot, SlotVersion};

use crate::errors::BodyError;
use crate::store::body::Members;
use crate::store::key::Table;

// A record as bodies and keys name it: by its type's name and its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordName {
    type_name: Box<str>,
    id: RecordId,
}

impl RecordName {
    pub fn new(type_name: &str, id: RecordId) -> Self {
        Self {
            type_name: type_name.into(),
            id,
        }
    }

    // The record an id of one type names, where the value is an id at all.
    pub fn named(registry: &Registry, target: TypeId, id: &Json) -> Option<Self> {
        let id = RecordId::new(id).ok()?;
        Some(Self::new(registry.type_decl_by_id(target).name(), id))
    }

    // The record a leaf of a field's value or of a command's arguments names, where it holds one.
    pub fn at_leaf(registry: &Registry, leaf: &Leaf, root: &Json) -> Option<Self> {
        match leaf.find(root) {
            Found::Value(id) => Self::named(registry, leaf.target(), id),
            Found::Absent | Found::OuterNull | Found::Null | Found::Malformed => None,
        }
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }
}

// A delta of one record as an intent, a prediction or a notice holds it: kept as it came, and read where the registry declares it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordDelta {
    name: RecordName,
    written: Json,
    places: Vec<(Box<str>, OrderKey)>,
    refers: Vec<RecordName>,
}

impl RecordDelta {
    // A delta by the wire's shape, whatever the registry declares: a queue may hold one written under another registry.
    pub fn decode(registry: &Registry, delta: &Json) -> Result<Self, RecordError> {
        let Some(members) = delta.as_object() else {
            return Err(RecordError::new("", RecordFault::NotAnObject(delta.kind())));
        };
        let type_name =
            members.get("t").ok_or(RecordError::new("", RecordFault::MissingMember("t")))?;
        let Some(type_name) = type_name.as_str() else {
            return Err(RecordError::new(
                "t",
                RecordFault::NotATypeName(type_name.kind()),
            ));
        };
        let id = members.get("id").ok_or(RecordError::new("", RecordFault::MissingMember("id")))?;
        let id =
            RecordId::new(id).map_err(|error| RecordError::new("id", RecordFault::Id(error)))?;

        if let Some(life) = members.get("life") {
            Life::decode(life).map_err(|error| error.within("life"))?;
        }
        if let Some(born) = members.get("born") {
            Born::decode(born).map_err(|error| error.within("born"))?;
        }
        let mut registers = Vec::new();
        for (field, register) in Part::Registers.members(members)? {
            let register = Register::decode(register);
            registers.push((
                &**field,
                register.map_err(|error| error.within(&format!("f.{field}")))?,
            ));
        }
        for (field, write) in Part::Texts.members(members)? {
            TextWrite::decode(write).map_err(|error| error.within(&format!("x.{field}")))?;
        }
        Part::Serials.members(members)?;

        // A type the registry does not declare is kept and pushed as it was committed, and names nothing but itself.
        let name = RecordName::new(type_name, id);
        let Some(type_decl) = registry.type_decl(type_name) else {
            return Ok(Self {
                name,
                written: delta.clone(),
                places: Vec::new(),
                refers: Vec::new(),
            });
        };

        // What the id is made of: a keyed type's id names the records its key leads to.
        let id_json = name.id().to_json();
        let mut refers: Vec<RecordName> = match type_decl.identity() {
            Identity::Keyed {
                key: IdRule::Ref(target),
                ..
            } => RecordName::named(registry, *target, &id_json).into_iter().collect(),
            Identity::Keyed {
                key: IdRule::Tuple(parts),
                ..
            } => {
                let ids = id_json.as_array().unwrap_or_default().iter();
                let named = parts
                    .iter()
                    .zip(ids)
                    .filter_map(|(part, id)| RecordName::named(registry, part.target(), id));
                named.collect()
            }
            Identity::Keyed {
                key: IdRule::Scalar(_),
                ..
            }
            | Identity::Minted { .. }
            | Identity::Derived { .. }
            | Identity::Singleton { .. } => Vec::new(),
        };

        // What its declared fields hold: a place in a list, a reference's id, each path the registry marks as one.
        let mut places = Vec::new();
        for (field, register) in &registers {
            let Some(field) = type_decl.field(field) else {
                continue;
            };

            let place = OrderKey::placed(field, register.value());
            places.extend(place.map(|key| (Box::from(field.name()), key)));

            let held = field.target().filter(|_| field.kind().holds_ids());
            refers.extend(
                held.and_then(|target| RecordName::named(registry, target, register.value())),
            );

            let leaves =
                type_decl.leaves().iter().filter(|leaf| leaf.base() == LeafBase::Field(field.id()));
            refers.extend(
                leaves.filter_map(|leaf| RecordName::at_leaf(registry, leaf, register.value())),
            );
        }

        Ok(Self {
            name,
            written: delta.clone(),
            places,
            refers,
        })
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    // Every record the delta touches: the one it writes, and each its id and values refer to.
    pub fn touched(&self) -> Vec<RecordName> {
        iter::once(&self.name).chain(&self.refers).cloned().collect()
    }

    // The place it writes in each list of its type: an order field's name and the key it sets.
    pub fn places(&self) -> &[(Box<str>, OrderKey)] {
        &self.places
    }

    // What its type declares of it, which is all a view draws: a life, a born, a field, a text or a rank the type does not declare is left out. A part a receipt versions stands at the stamp the server accepted.
    pub fn declared(&self, type_decl: &Arc<TypeDecl>, accepted: &[SlotVersion]) -> Delta {
        let accepted_stamp = |slot: Slot, written: Stamp| match accepted
            .iter()
            .find(|version| version.slot() == slot)
        {
            Some(
                SlotVersion::Born(stamp) | SlotVersion::Life(stamp) | SlotVersion::Field(_, stamp),
            ) => *stamp,
            Some(SlotVersion::Text(..)) | None => written,
        };
        let part = |part: Part| {
            let members = self.written.get(part.name()).and_then(Json::as_object);
            members.map(Object::members).unwrap_or_default()
        };

        let mut lattices = Lattices::new(type_decl);
        if let Some(life) = self.written.get("life").and_then(|life| Life::decode(life).ok()) {
            let life = Life::new(life.state(), accepted_stamp(Slot::Life, life.stamp()));
            lattices = lattices.clone().with_life(life).unwrap_or(lattices);
        }
        if let Some(born) = self.written.get("born").and_then(|born| Born::decode(born).ok()) {
            let born = Born::new(accepted_stamp(Slot::Born, born.stamp()));
            lattices = lattices.clone().with_born(born).unwrap_or(lattices);
        }
        for (name, register) in part(Part::Registers) {
            let Some(field) = type_decl.field(name) else {
                continue;
            };
            let Ok(register) = Register::decode(register) else {
                continue;
            };

            let stamp = accepted_stamp(Slot::Field(name.clone()), register.stamp());
            let register = Register::new(register.value().clone(), stamp);
            lattices = lattices.clone().with_register(field, register).unwrap_or(lattices);
        }

        let mut declared = Delta::new(lattices);
        for (name, write) in part(Part::Texts) {
            let Some(field) = type_decl.field(name) else {
                continue;
            };
            let Ok(write) = TextWrite::decode(write) else {
                continue;
            };

            declared = declared.clone().with_text(field, write).unwrap_or(declared);
        }

        declared
    }

    // The serials a command predicted for it, each under the name it was written by.
    pub fn serials(&self) -> Vec<(&str, Serial)> {
        let predicted = self.written.get(Part::Serials.name()).and_then(Json::as_object);
        let predicted = predicted.map(Object::members).unwrap_or_default().iter();
        predicted.filter_map(|(name, serial)| Some((&**name, Serial::parse(serial)?))).collect()
    }

    // The delta as it was committed, which is what a push carries.
    pub fn to_json(&self) -> Json {
        self.written.clone()
    }
}

// What a write is held to: the stamp a field of a record must still bear, or none for a field never written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    name: RecordName,
    field: Box<str>,
    stamp: Option<Stamp>,
}

impl Guard {
    // A guard by the wire's shape: a type or a field its registry does not declare is kept as it came.
    pub fn decode(table: Table, guard: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "guard", guard, &["t", "id", "field", "stamp"])?;
        let id = RecordId::new(members.required("id")?);
        let stamp = match members.nullable("stamp")? {
            Some(stamp) => {
                Some(Stamp::decode(stamp).map_err(|_| members.not_a("stamp", "a stamp or null"))?)
            }
            None => None,
        };

        Ok(Self {
            name: RecordName::new(
                members.text("t")?,
                id.map_err(|_| members.not_a("id", "a record id"))?,
            ),
            field: members.text("field")?.into(),
            stamp,
        })
    }

    pub fn to_json(&self) -> Json {
        let stamp = self.stamp.as_ref().map_or(Json::Null, Stamp::to_json);
        let guard = ObjectBuilder::new()
            .str("t", self.name.type_name())
            .json("id", self.name.id().to_json())
            .str("field", &self.field)
            .json("stamp", stamp);
        guard.object()
    }
}

// A command an intent calls, with the records its arguments refer to.
#[derive(Clone, Debug, PartialEq)]
pub struct Cmd {
    name: Box<str>,
    args: Json,
    refers: Vec<RecordName>,
}

impl Cmd {
    // A command by the wire's shape: one its registry does not declare is kept as it came, and refers to nothing.
    pub fn decode(table: Table, registry: &Registry, cmd: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "cmd", cmd, &["name", "args"])?;
        let name = members.text("name")?;
        let args = members.required("args")?;

        let command = registry.command_id(name).map(|id| registry.command(id));
        let leaves = command.iter().flat_map(|command| command.leaves());
        let refers = leaves.filter_map(|leaf| RecordName::at_leaf(registry, leaf, args));

        Ok(Self {
            name: name.into(),
            args: args.clone(),
            refers: refers.collect(),
        })
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new().str("name", &self.name).json("args", self.args.clone()).object()
    }
}

// What one gesture wrote for one scope: deltas, the guards they are held to, and a command. Its number is its entry's.
#[derive(Clone, Debug, PartialEq)]
pub struct Intent {
    scope: ScopeRef,
    gesture: GestureId,
    deltas: Option<Vec<RecordDelta>>,
    guards: Option<Vec<Guard>>,
    cmd: Option<Cmd>,
}

impl Intent {
    // The wire's members; `n` rides there too, and is read by the entry, whose standing it is.
    const MEMBERS: [&str; 6] = ["scope", "gestureId", "d", "guard", "cmd", "n"];

    pub fn decode(table: Table, registry: &Registry, intent: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "intent", intent, &Self::MEMBERS)?;
        let scope = ScopeRef::new(members.text("scope")?);
        let deltas = match members.optional_items("d")? {
            Some(deltas) => Some(Self::deltas(table, registry, deltas)?),
            None => None,
        };
        let guards = match members.optional_items("guard")? {
            Some(guards) => {
                let guards = guards.iter().map(|guard| Guard::decode(table, guard));
                Some(guards.collect::<Result<Vec<Guard>, BodyError>>()?)
            }
            None => None,
        };
        let cmd = match members.get("cmd") {
            Some(cmd) => Some(Cmd::decode(table, registry, cmd)?),
            None => None,
        };

        Ok(Self {
            scope: scope.map_err(|_| members.not_a("scope", "a scope"))?,
            gesture: GestureId::new(members.text("gestureId")?),
            deltas,
            guards,
            cmd,
        })
    }

    // A list of deltas, as an intent, a prediction and a notice each hold one.
    pub fn deltas(
        table: Table,
        registry: &Registry,
        deltas: &[Json],
    ) -> Result<Vec<RecordDelta>, BodyError> {
        let deltas = deltas.iter().map(|delta| RecordDelta::decode(registry, delta));
        let deltas: Result<Vec<RecordDelta>, RecordError> = deltas.collect();
        deltas.map_err(|error| BodyError::record(table, error))
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn gesture(&self) -> &GestureId {
        &self.gesture
    }

    pub fn written(&self) -> &[RecordDelta] {
        self.deltas.as_deref().unwrap_or_default()
    }

    // Every record the intent names or refers to: through its deltas, its guards and its command's arguments.
    pub fn touched(&self) -> Vec<RecordName> {
        let written = self.written().iter();
        let by_deltas = written.flat_map(RecordDelta::touched);
        let by_guards = self.guards.iter().flatten().map(|guard| guard.name.clone());
        let by_command = self.cmd.iter().flat_map(|cmd| cmd.refers.clone());

        by_deltas.chain(by_guards).chain(by_command).collect()
    }

    // The intent as the wire carries it, numbered once its entry is.
    pub fn to_json(&self, n: Option<u64>) -> Json {
        let mut intent = ObjectBuilder::new()
            .str("scope", &self.scope.to_string())
            .str("gestureId", self.gesture.as_str());
        if let Some(n) = n {
            intent = intent.count("n", n);
        }
        if let Some(deltas) = &self.deltas {
            intent = intent.json(
                "d",
                Json::Array(deltas.iter().map(RecordDelta::to_json).collect()),
            );
        }
        if let Some(guards) = &self.guards {
            intent = intent.json(
                "guard",
                Json::Array(guards.iter().map(Guard::to_json).collect()),
            );
        }
        if let Some(cmd) = &self.cmd {
            intent = intent.json("cmd", cmd.to_json());
        }

        intent.object()
    }
}

// A command's predicted deltas in one scope, and how that scope's answer stands: its seq, and whether a cursor covers it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopedPrediction {
    scope: ScopeRef,
    deltas: Vec<RecordDelta>,
    result_seq: Option<u64>,
    covered: bool,
}

impl ScopedPrediction {
    // What was written of it and how it stands, apart in an entry and together in a notice; a member a newer build added is passed over.
    pub fn decode(
        table: Table,
        registry: &Registry,
        written: &Json,
        standing: &Json,
    ) -> Result<Self, BodyError> {
        let written = Members::open(table, "predictions", written)?;
        let standing = Members::open(table, "predictions", standing)?;
        let scope = ScopeRef::new(written.text("scope")?);

        Ok(Self {
            scope: scope.map_err(|_| written.not_a("scope", "a scope"))?,
            deltas: Intent::deltas(table, registry, written.items("d")?)?,
            result_seq: standing.optional_count("resultSeq")?,
            covered: standing.mark("covered")?,
        })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn deltas(&self) -> &[RecordDelta] {
        &self.deltas
    }

    // Whether a cursor of its scope covers its answer, from when on the scope's confirmed rows say what it predicted.
    pub fn covered(&self) -> bool {
        self.covered
    }

    pub fn written(&self) -> ObjectBuilder {
        let deltas = self.deltas.iter().map(RecordDelta::to_json).collect();
        ObjectBuilder::new().str("scope", &self.scope.to_string()).json("d", Json::Array(deltas))
    }

    // How it stands, added to what the builder already holds of it.
    pub fn standing(&self, prediction: ObjectBuilder) -> ObjectBuilder {
        let prediction = match self.result_seq {
            Some(seq) => prediction.count("resultSeq", seq),
            None => prediction,
        };
        if self.covered {
            return prediction.bool("covered", true);
        }

        prediction
    }
}
