use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{Delta, TextWrite};
use sync_core::errors::{RecordError, RecordFault};
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::order_key::OrderKey;
use sync_core::record::{Born, Lattices, Life, LifeState, Part, Register};
use sync_core::seq::Serial;
use sync_core::stamp::Stamp;
use sync_core::versions::{Slot, SlotVersion};

use crate::errors::BodyError;
use crate::model::references::{RecordMap, RecordName, Reference, Traversal};
use crate::store::body::Members;
use crate::store::key::Table;

// A delta of one record as an intent, a prediction or a notice holds it in its scope: kept as it came, and read where the registry declares it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordDelta {
    name: RecordName,
    written: Json,
    places: Vec<(Box<str>, OrderKey)>,
    touched: Vec<Reference>,
}

impl RecordDelta {
    // A delta of `scope` by the wire's shape, whatever the registry declares: a queue may hold one written under another registry.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        delta: &Json,
    ) -> Result<Self, RecordError> {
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

        let name = RecordName::new(type_name, id);
        Ok(Self::as_written(
            registry,
            scope,
            name,
            &registers,
            delta.clone(),
        ))
    }

    // The delta a commit makes of one record of `scope`: its name, the born and the life it carries, the registers it writes and the texts it edits, each where it has one.
    pub fn new(
        registry: &Registry,
        scope: &ScopeRef,
        name: RecordName,
        born: Option<Born>,
        life: Option<Life>,
        registers: &[(&str, Register)],
        texts: &[(&str, TextWrite)],
    ) -> Self {
        let mut written =
            ObjectBuilder::new().str("t", name.type_name()).json("id", name.id().to_json());
        if let Some(born) = born {
            written = written.json("born", born.to_json());
        }
        if let Some(life) = life {
            written = written.json("life", life.to_json());
        }
        if !registers.is_empty() {
            let fields =
                registers.iter().fold(ObjectBuilder::new(), |fields, (field, register)| {
                    fields.json(field, register.to_json())
                });
            written = written.json(Part::Registers.name(), fields.object());
        }
        if !texts.is_empty() {
            let writes = texts.iter().fold(ObjectBuilder::new(), |writes, (field, write)| {
                writes.json(field, write.to_json())
            });
            written = written.json(Part::Texts.name(), writes.object());
        }

        Self::as_written(registry, scope, name, registers, written.object())
    }

    // The delta with the serials a command predicts for its record. A serial names no record and places none, so what the delta touches stands.
    pub fn with_serials(self, serials: &[(&str, Serial)]) -> Self {
        if serials.is_empty() {
            return self;
        }

        let numbers = serials.iter().fold(ObjectBuilder::new(), |numbers, (field, serial)| {
            numbers.count(field, serial.get())
        });
        let held = self.written.as_object().map(Object::members).unwrap_or_default();
        let written = held.iter().fold(ObjectBuilder::new(), |written, (name, member)| {
            written.json(name, member.clone())
        });
        let written = written.json(Part::Serials.name(), numbers.object());

        Self {
            written: written.object(),
            ..self
        }
    }

    // The delta with these slots of it alone beside its born, or with every value it holds and these.
    pub fn only(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        slots: &[&Slot],
        every_value: bool,
    ) -> Self {
        let named = |part: Part, name: &str| {
            slots.iter().any(|slot| match slot {
                Slot::Field(field) => part == Part::Registers && **field == *name,
                Slot::Text(field) => part == Part::Texts && **field == *name,
                Slot::Born | Slot::Life => false,
            })
        };

        let mut written = ObjectBuilder::new()
            .str("t", self.name.type_name())
            .json("id", self.name.id().to_json());
        if let Some(born) = self.written.get("born") {
            written = written.json("born", born.clone());
        }
        if let Some(life) = self.written.get("life").filter(|_| slots.contains(&&Slot::Life)) {
            written = written.json("life", life.clone());
        }
        for part in [Part::Registers, Part::Texts] {
            let members = self.written.get(part.name()).and_then(Json::as_object);
            let members = members.map(Object::members).unwrap_or_default().iter();
            let kept = members.filter(|(name, _)| every_value || named(part, name));
            let kept: BTreeMap<Box<str>, Json> = kept.cloned().collect();
            if !kept.is_empty() {
                written = written.json(part.name(), Json::Object(Object::new(kept)));
            }
        }

        let written = written.object();
        let registers = written.get(Part::Registers.name()).and_then(Json::as_object);
        let registers = registers.map(Object::members).unwrap_or_default().iter();
        let registers: Vec<(&str, Register)> = registers
            .filter_map(|(field, register)| Some((&**field, Register::decode(register).ok()?)))
            .collect();
        Self::as_written(
            registry,
            scope,
            self.name.clone(),
            &registers,
            written.clone(),
        )
    }

    // A delta from its form and the registers that form holds, as both its ways in make it: what it touches, and the place each order field it writes takes in its list.
    fn as_written(
        registry: &Registry,
        scope: &ScopeRef,
        name: RecordName,
        registers: &[(&str, Register)],
        written: Json,
    ) -> Self {
        // A type the registry does not declare is kept and pushed as it was committed: it touches nothing but itself and writes no place.
        let touched = Reference::touched(registry, scope, &name, &written);
        let declared = registry.type_decl(name.type_name());

        let fields = registers.iter().filter_map(|(field, register)| {
            let field = declared?.field(field)?;
            Some((field, register))
        });
        let places = fields.filter_map(|(field, register)| {
            let place = OrderKey::placed(field, register.value())?;
            Some((Box::from(field.name()), place))
        });

        Self {
            name,
            places: places.collect(),
            written,
            touched,
        }
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    // Every record the delta touches, each in the scope it lives in: first the one it writes, then each its id and values refer to.
    pub fn touched(&self) -> &[Reference] {
        &self.touched
    }

    // The place it writes in each list of its type: an order field's name and the key it sets.
    pub fn places(&self) -> &[(Box<str>, OrderKey)] {
        &self.places
    }

    // The life it writes, where it writes one: what makes its record alive or dead, and at which stamp.
    pub fn life(&self) -> Option<Life> {
        self.written.get("life").and_then(|life| Life::decode(life).ok())
    }

    // The birth it carries, where it carries one: a record made alive at its born is one the delta creates.
    pub fn born(&self) -> Option<Born> {
        self.written.get("born").and_then(|born| Born::decode(born).ok())
    }

    // The stamps of its life, its born and its registers. A text is edited under its entry's own, and a serial bears none.
    pub fn stamps(&self) -> Vec<Stamp> {
        let life = self.life().map(|life| life.stamp());
        let born = self.born().map(|born| born.stamp());
        let registers = self.written.get(Part::Registers.name()).and_then(Json::as_object);
        let registers = registers.map(Object::members).unwrap_or_default().iter();
        let registers = registers.filter_map(|(_, register)| Register::decode(register).ok());

        let stamps = life.into_iter().chain(born);
        stamps.chain(registers.map(|register| register.stamp())).collect()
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

    // The stamp a slot of it bears; none where it writes none there, and none of a text, which bears its entry's own.
    pub fn stamp(&self, slot: &Slot) -> Option<Stamp> {
        match slot {
            Slot::Born => self.born().map(|born| born.stamp()),
            Slot::Life => self.life().map(|life| life.stamp()),
            Slot::Field(field) => {
                let registers = self.written.get(Part::Registers.name())?;
                Register::decode(registers.get(field)?).ok().map(|register| register.stamp())
            }
            Slot::Text(_) => None,
        }
    }

    // Its life and each register it writes, where that bears a stamp no older than `since`: what an entry of that stamp wrote itself. An older one is a life a keyed put carries as it stood.
    pub fn slots_since(&self, since: &Stamp) -> Vec<Slot> {
        let registers = self.written.get(Part::Registers.name()).and_then(Json::as_object);
        let registers = registers.map(Object::members).unwrap_or_default().iter();
        let fields = registers.map(|(field, _)| Slot::Field(field.clone()));

        let slots = [Slot::Life].into_iter().chain(fields);
        slots.filter(|slot| self.stamp(slot).is_some_and(|stamp| stamp >= *since)).collect()
    }

    // Whether it makes its record: alive from the stamp it is born at.
    pub fn creates(&self) -> bool {
        let life = self.life().filter(|life| life.is_alive());
        life.is_some_and(|life| self.stamp(&Slot::Born) == Some(life.stamp()))
    }

    // The delta with a slot it writes at another stamp, its value as it was. One that writes nothing there stands. A stamp names no record and places none, so what the delta touches stands with it.
    pub fn restamped(self, slot: &Slot, stamp: Stamp) -> Self {
        let restamped = |pair: &Json| {
            let value = pair.as_array().and_then(|pair| pair.first()).cloned();
            Json::Array([value.unwrap_or(Json::Null), stamp.to_json()].into())
        };
        let changed = match slot {
            Slot::Born => self.written.get("born").map(|_| ("born", stamp.to_json())),
            Slot::Life => self.written.get("life").map(|life| ("life", restamped(life))),
            Slot::Field(field) => {
                let registers = self.written.get(Part::Registers.name());
                let register = registers.and_then(|registers| registers.get(field));
                registers.and_then(Json::as_object).zip(register).map(|(registers, register)| {
                    let registers = registers.with_member(field, restamped(register));
                    (Part::Registers.name(), Json::Object(registers))
                })
            }
            Slot::Text(_) => None,
        };
        let (Some((member, value)), Some(held)) = (changed, self.written.as_object()) else {
            return self;
        };

        let written = Json::Object(held.with_member(member, value));
        Self { written, ..self }
    }

    // The delta with each text it edits based on that text itself, in place of the revision its server no longer has. A text with no base kept stands.
    pub fn with_text_bases(self, base_texts: &BTreeMap<Box<str>, Json>) -> Self {
        let texts = self.written.get(Part::Texts.name()).and_then(Json::as_object);
        let (Some(texts), Some(held)) = (texts, self.written.as_object()) else {
            return self;
        };

        let mut based = texts.clone();
        for (field, write) in texts.members() {
            let (Some(write), Some(text)) = (write.as_object(), base_texts.get(field)) else {
                continue;
            };
            let base = ObjectBuilder::new().json("text", text.clone()).object();
            based = based.with_member(field, Json::Object(write.with_member("base", base)));
        }

        let written = Json::Object(held.with_member(Part::Texts.name(), Json::Object(based)));
        Self { written, ..self }
    }

    // The texts it edits, each under the name it was written by.
    pub fn texts(&self) -> Vec<(&str, TextWrite)> {
        let edited = self.written.get(Part::Texts.name()).and_then(Json::as_object);
        let edited = edited.map(Object::members).unwrap_or_default().iter();
        edited.filter_map(|(name, write)| Some((&**name, TextWrite::decode(write).ok()?))).collect()
    }

    // The serials a command predicted for it, each under the name it was written by.
    pub fn serials(&self) -> Vec<(&str, Serial)> {
        let predicted = self.written.get(Part::Serials.name()).and_then(Json::as_object);
        let predicted = predicted.map(Object::members).unwrap_or_default().iter();
        predicted.filter_map(|(name, serial)| Some((&**name, Serial::parse(serial)?))).collect()
    }

    // Whether a string or a member's name of it holds U+0000, which no store and no wire takes.
    pub fn holds_nul(&self) -> bool {
        self.written.holds_nul()
    }

    // The delta as a write map renames it: its record, each record it names and the scope it stands in.
    pub fn renamed(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        map: &RecordMap,
    ) -> Result<Self, RecordError> {
        let written = match registry.type_decl(self.name.type_name()) {
            Some(declared) => Traversal::new(registry, declared).renamed(scope, &self.written, map),
            None => self.written.clone(),
        };
        Self::decode(registry, &map.scope(scope), &written)
    }

    // Each register it writes, by its field's name.
    pub fn registers(&self) -> Vec<(Box<str>, Register)> {
        let registers = self.written.get(Part::Registers.name()).and_then(Json::as_object);
        let registers = registers.map(Object::members).unwrap_or_default().iter();
        let registers = registers.filter_map(|(field, register)| {
            Some((field.clone(), Register::decode(register).ok()?))
        });
        registers.collect()
    }

    // The delta as the one that makes its record, alive and born at a stamp.
    pub fn born_at(self, stamp: Stamp) -> Self {
        let Some(held) = self.written.as_object() else {
            return self;
        };

        let written = held.with_member("born", stamp.to_json());
        let written = written.with_member("life", Life::new(LifeState::Alive, stamp).to_json());
        Self {
            written: Json::Object(written),
            ..self
        }
    }

    // The delta with these values beside its own, which stand where it has them.
    pub fn with_registers_beneath(self, beneath: &[(Box<str>, Register)]) -> Self {
        let registers = self.written.get(Part::Registers.name()).and_then(Json::as_object);
        let mut fields = registers.cloned().unwrap_or(Object::new(BTreeMap::new()));
        for (field, register) in beneath {
            if fields.get(field).is_none() {
                fields = fields.with_member(field, register.to_json());
            }
        }
        let Some(held) = self.written.as_object() else {
            return self;
        };

        let written = Json::Object(held.with_member(Part::Registers.name(), Json::Object(fields)));
        Self { written, ..self }
    }

    // The delta as it was committed, which is what a push carries.
    pub fn to_json(&self) -> Json {
        self.written.clone()
    }
}

// What a write is held to in its scope: the stamp a field of a record must still bear, or none for a field never written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guard {
    name: RecordName,
    field: Box<str>,
    stamp: Option<Stamp>,
    touched: Vec<Reference>,
}

impl Guard {
    // A guard of `scope` on one field of a record, at the stamp that field bears where the guard was made.
    pub fn new(
        registry: &Registry,
        scope: &ScopeRef,
        name: RecordName,
        field: &str,
        stamp: Option<Stamp>,
    ) -> Self {
        let guard = Self {
            name,
            field: field.into(),
            stamp,
            touched: Vec::new(),
        };
        let touched = Reference::touched(registry, scope, &guard.name, &guard.to_json());

        Self { touched, ..guard }
    }

    // A guard of `scope` by the wire's shape: a type or a field its registry does not declare is kept as it came.
    pub fn decode(
        table: Table,
        registry: &Registry,
        scope: &ScopeRef,
        guard: &Json,
    ) -> Result<Self, BodyError> {
        let members = Members::new(table, "guard", guard, &["t", "id", "field", "stamp"])?;
        let id = RecordId::new(members.required("id")?);
        let stamp = match members.nullable("stamp")? {
            Some(stamp) => {
                Some(Stamp::decode(stamp).map_err(|_| members.not_a("stamp", "a stamp or null"))?)
            }
            None => None,
        };
        let type_name = members.text("t")?;
        let id = id.map_err(|_| members.not_a("id", "a record id"))?;

        let name = RecordName::new(type_name, id);
        Ok(Self::new(
            registry,
            scope,
            name,
            members.text("field")?,
            stamp,
        ))
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn stamp(&self) -> Option<&Stamp> {
        self.stamp.as_ref()
    }

    // The guard at the stamp the field it holds a write to bears once that field's own write took another.
    pub fn restamped(self, stamp: Stamp) -> Self {
        Self {
            stamp: Some(stamp),
            ..self
        }
    }

    // The guard as a write map renames the record it guards.
    pub fn renamed(&self, registry: &Registry, scope: &ScopeRef, map: &RecordMap) -> Self {
        let name = map.renamed_name(registry, scope, &self.name);
        Self::new(registry, &map.scope(scope), name, &self.field, self.stamp)
    }

    // Every record the guard touches, each in the scope it lives in: first the one it guards, then each that one's id names, as a delta's.
    pub fn touched(&self) -> &[Reference] {
        &self.touched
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

// A command an intent calls, with the records its arguments name: those it refers to, and those it proposes to create.
#[derive(Clone, Debug, PartialEq)]
pub struct Cmd {
    name: Box<str>,
    args: Json,
    touched: Vec<Reference>,
}

impl Cmd {
    // A command called from `scope` by its name and its arguments.
    pub fn new(registry: &Registry, scope: &ScopeRef, name: &str, args: Json) -> Self {
        let cmd = Self {
            name: name.into(),
            args,
            touched: Vec::new(),
        };
        let declared = registry.command_id(name).map(|id| registry.command(id));
        let touched = declared.map(|declared| {
            Traversal::command(registry, declared).references(scope, &cmd.to_json())
        });

        Self {
            touched: touched.unwrap_or_default(),
            ..cmd
        }
    }

    // A command called from `scope`, by the wire's shape: one its registry does not declare is kept as it came, and touches nothing.
    pub fn decode(
        table: Table,
        registry: &Registry,
        scope: &ScopeRef,
        cmd: &Json,
    ) -> Result<Self, BodyError> {
        let members = Members::new(table, "cmd", cmd, &["name", "args"])?;
        let name = members.text("name")?;
        let args = members.required("args")?;

        Ok(Self::new(registry, scope, name, args.clone()))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    // The command as a write map renames the records its arguments name.
    pub fn renamed(&self, registry: &Registry, scope: &ScopeRef, map: &RecordMap) -> Self {
        let declared = registry.command_id(&self.name).map(|id| registry.command(id));
        let renamed = declared.map(|declared| {
            Traversal::command(registry, declared).renamed(scope, &self.to_json(), map)
        });
        let args = renamed.as_ref().and_then(|cmd| cmd.get("args")).unwrap_or(&self.args);

        Self::new(registry, &map.scope(scope), &self.name, args.clone())
    }

    // Every record its arguments name, each in the scope it lives in.
    pub fn touched(&self) -> &[Reference] {
        &self.touched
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

    // What a gesture wrote for one scope: its deltas, the guards that go with them and the command it calls. An intent holds neither list where it is empty.
    pub fn new(
        scope: ScopeRef,
        gesture: GestureId,
        deltas: Vec<RecordDelta>,
        guards: Vec<Guard>,
        cmd: Option<Cmd>,
    ) -> Self {
        Self {
            scope,
            gesture,
            deltas: Some(deltas).filter(|deltas| !deltas.is_empty()),
            guards: Some(guards).filter(|guards| !guards.is_empty()),
            cmd,
        }
    }

    pub fn decode(table: Table, registry: &Registry, intent: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "intent", intent, &Self::MEMBERS)?;
        let scope = members.scope("scope")?;
        let deltas = match members.optional_items("d")? {
            Some(deltas) => Some(Self::deltas(table, registry, &scope, deltas)?),
            None => None,
        };
        let guards = match members.optional_items("guard")? {
            Some(guards) => {
                let guards =
                    guards.iter().map(|guard| Guard::decode(table, registry, &scope, guard));
                Some(guards.collect::<Result<Vec<Guard>, BodyError>>()?)
            }
            None => None,
        };
        let cmd = match members.get("cmd") {
            Some(cmd) => Some(Cmd::decode(table, registry, &scope, cmd)?),
            None => None,
        };

        Ok(Self {
            scope,
            gesture: GestureId::new(members.text("gestureId")?),
            deltas,
            guards,
            cmd,
        })
    }

    // A list of deltas of one scope, as an intent, a prediction and a notice each hold one.
    pub fn deltas(
        table: Table,
        registry: &Registry,
        scope: &ScopeRef,
        deltas: &[Json],
    ) -> Result<Vec<RecordDelta>, BodyError> {
        let deltas = deltas.iter().map(|delta| RecordDelta::decode(registry, scope, delta));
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

    pub fn guards(&self) -> &[Guard] {
        self.guards.as_deref().unwrap_or_default()
    }

    pub fn cmd(&self) -> Option<&Cmd> {
        self.cmd.as_ref()
    }

    // The intent with another delta at one of its places. A place it has none at changes nothing.
    pub fn with_delta(mut self, place: usize, delta: RecordDelta) -> Self {
        let held = self.deltas.as_mut().and_then(|deltas| deltas.get_mut(place));
        if let Some(held) = held {
            *held = delta;
        }

        self
    }

    // The intent as a write map renames everything it names, its scope with the record that governs it.
    pub fn renamed(
        self,
        registry: &Registry,
        map: &RecordMap,
        recalled: BTreeMap<RecordName, RecordId>,
    ) -> Result<Self, RecordError> {
        let deltas = match &self.deltas {
            Some(deltas) => {
                let deltas = deltas.iter().map(|delta| delta.renamed(registry, &self.scope, map));
                Some(deltas.collect::<Result<Vec<RecordDelta>, RecordError>>()?)
            }
            None => None,
        };
        let guards = self.guards.as_ref().map(|guards| {
            guards.iter().map(|guard| guard.renamed(registry, &self.scope, map)).collect()
        });
        let called = map.clone().with_recalled(recalled);
        let cmd = self.cmd.as_ref().map(|cmd| cmd.renamed(registry, &self.scope, &called));

        Ok(Self {
            scope: map.scope(&self.scope),
            deltas,
            guards,
            cmd,
            ..self
        })
    }

    pub fn with_guards(self, guards: Vec<Guard>) -> Self {
        Self {
            guards: Some(guards).filter(|guards| !guards.is_empty()),
            ..self
        }
    }

    // The intent as a fold leaves it: without the deltas at `places`, the guards on the records those wrote, the guards at `guard_places` and, where it goes, its command. A list left with nothing is held no longer.
    pub fn without(
        self,
        places: &BTreeSet<usize>,
        cmd_gone: bool,
        guard_places: &BTreeSet<usize>,
    ) -> Self {
        let written = self.deltas.unwrap_or_default().into_iter().enumerate();
        let (removed, kept): (Vec<_>, Vec<_>) =
            written.partition(|(place, _)| places.contains(place));
        let removed: BTreeSet<RecordName> =
            removed.into_iter().map(|(_, delta)| delta.name).collect();

        let deltas: Vec<RecordDelta> = kept.into_iter().map(|(_, delta)| delta).collect();
        let guards = self.guards.unwrap_or_default().into_iter().enumerate();
        let guards = guards.filter(|(place, guard)| {
            !guard_places.contains(place) && !removed.contains(&guard.name)
        });
        let guards: Vec<Guard> = guards.map(|(_, guard)| guard).collect();

        Self {
            deltas: Some(deltas).filter(|deltas| !deltas.is_empty()),
            guards: Some(guards).filter(|guards| !guards.is_empty()),
            cmd: self.cmd.filter(|_| !cmd_gone),
            ..self
        }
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
        let scope = written.scope("scope")?;
        let deltas = Intent::deltas(table, registry, &scope, written.items("d")?)?;

        Ok(Self {
            scope,
            deltas,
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

    pub fn with_deltas(self, deltas: Vec<RecordDelta>) -> Self {
        Self { deltas, ..self }
    }

    // The prediction with another delta at one of its places. A place it has none at changes nothing.
    pub fn with_delta(mut self, place: usize, delta: RecordDelta) -> Self {
        if let Some(held) = self.deltas.get_mut(place) {
            *held = delta;
        }

        self
    }

    // The prediction as a write map renames everything it names, its scope with the record that governs it.
    pub fn renamed(self, registry: &Registry, map: &RecordMap) -> Result<Self, RecordError> {
        let deltas = self.deltas.iter().map(|delta| delta.renamed(registry, &self.scope, map));
        Ok(Self {
            deltas: deltas.collect::<Result<Vec<RecordDelta>, RecordError>>()?,
            scope: map.scope(&self.scope),
            ..self
        })
    }

    // Nothing predicted in a scope, whose answer is still to come.
    pub fn empty(scope: ScopeRef) -> Self {
        Self {
            scope,
            deltas: Vec::new(),
            result_seq: None,
            covered: false,
        }
    }

    // The prediction once its command is answered, at the seq its scope had then, or at none where the command left no scope there: nothing is to come, so it is covered at once.
    pub fn answered(self, seq: Option<u64>) -> Self {
        match seq {
            Some(seq) => Self {
                result_seq: Some(seq),
                ..self
            },
            None => Self {
                covered: true,
                ..self
            },
        }
    }

    // One prediction of a scope that two names led to: what both predicted, covered once both are, at the later answer.
    pub fn joined(mut self, other: Self) -> Self {
        self.deltas.extend(other.deltas);
        Self {
            result_seq: self.result_seq.max(other.result_seq),
            covered: self.covered && other.covered,
            ..self
        }
    }

    pub fn result_seq(&self) -> Option<u64> {
        self.result_seq
    }

    // The prediction once its answer is lost: no cursor covers it, and it is drawn again.
    pub fn unanswered(self) -> Self {
        Self {
            result_seq: None,
            covered: false,
            ..self
        }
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

#[cfg(test)]
mod tests {
    use sync_core::declarations::leaves::Role;

    use super::*;

    #[test]
    fn a_delta_touches_its_own_record_once_and_first_then_each_record_its_id_and_values_name() {
        let probe = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(probe).unwrap()).unwrap();
        let named = |role: Role, scope: &str, type_name: &str, id: &str| {
            let id = RecordId::new(&Json::parse(id.as_bytes()).unwrap()).unwrap();
            Reference::new(
                role,
                ScopeRef::new(scope).unwrap(),
                RecordName::new(type_name, id),
            )
        };
        let touched = |scope: &str, delta: &str| {
            let delta = Json::parse(delta.as_bytes()).unwrap();
            let delta = RecordDelta::decode(&registry, &ScopeRef::new(scope).unwrap(), &delta);
            delta.unwrap().touched().to_vec()
        };

        let link = touched(
            "tree/b_00000001",
            r#"{"t": "link", "id": ["big", "small"]}"#,
        );
        let mark = touched(
            "self/overlay/b_00000001",
            r#"{"t": "mark", "id": "big", "f": {"opens": ["b_00000002", "5:1:a"]}}"#,
        );
        let meta = touched("tree/b_00000001", r#"{"t": "meta", "id": "meta"}"#);
        let undeclared = touched("tree/b_00000001", r#"{"t": "ghost", "id": "big"}"#);

        assert_eq!(
            link,
            [
                named(
                    Role::Identity,
                    "tree/b_00000001",
                    "link",
                    r#"["big", "small"]"#
                ),
                named(Role::Ordinary, "tree/b_00000001", "tag", r#""big""#),
                named(Role::Ordinary, "tree/b_00000001", "tag", r#""small""#),
            ]
        );
        assert_eq!(
            mark,
            [
                named(
                    Role::Identity,
                    "self/overlay/b_00000001",
                    "mark",
                    r#""big""#
                ),
                named(Role::Ordinary, "tree/b_00000001", "tag", r#""big""#),
                named(Role::Ordinary, "self/probe", "board", r#""b_00000002""#),
            ]
        );
        assert_eq!(
            meta,
            [named(
                Role::Identity,
                "tree/b_00000001",
                "meta",
                r#""meta""#
            )]
        );
        assert_eq!(
            undeclared,
            [named(
                Role::Identity,
                "tree/b_00000001",
                "ghost",
                r#""big""#
            )]
        );
    }
}
