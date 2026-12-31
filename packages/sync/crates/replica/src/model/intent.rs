use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{Delta, TextBase, TextWrite};
use sync_core::errors::{RecordError, RecordFault};
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::json::{CanonicalWalk, Json, Object, ObjectBuilder};
use sync_core::order_key::OrderKey;
use sync_core::record::{Born, Lattices, Life, LifeState, Part, Register};
use sync_core::seq::Serial;
use sync_core::stamp::Stamp;
use sync_core::versions::{Slot, SlotVersion};

use crate::errors::BodyError;
use crate::model::references::{Holder, RecordMap, RecordName, Reference, Root, Traversal};
use crate::store::body::Members;
use crate::store::key::Table;

// The values a delta writes in one of its parts, each under the name it was written by, in the order a canonical text has those names.
#[derive(Clone, Debug, PartialEq)]
struct NamedValues<T> {
    values: Vec<(Box<str>, T)>,
}

impl<T: Clone> NamedValues<T> {
    fn new(values: &[(&str, T)]) -> Self {
        let mut named = Self { values: Vec::new() };
        for (name, value) in values {
            named.put(name, value.clone());
        }

        named
    }

    // The values of a part where a canonical text goes on with one, each as `value` reads it.
    fn read(
        text: &mut CanonicalWalk<'_>,
        value: fn(&mut CanonicalWalk<'_>) -> Option<T>,
    ) -> Option<Self> {
        let mut values: Vec<(Box<str>, T)> = Vec::new();
        text.sign(b'{')?;
        while let Some(name) = text.next_member(values.last().map(|(name, _)| &**name))? {
            values.push((name.into(), value(text)?));
        }

        Some(Self { values })
    }

    fn place(&self, name: &str) -> Result<usize, usize> {
        self.values.binary_search_by(|(held, _)| Object::compare_keys(held, name))
    }

    fn get(&self, name: &str) -> Option<&T> {
        self.values.get(self.place(name).ok()?).map(|(_, value)| value)
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut T> {
        let place = self.place(name).ok()?;
        self.values.get_mut(place).map(|(_, value)| value)
    }

    fn put(&mut self, name: &str, value: T) {
        match self.place(name) {
            Ok(place) => self.values[place].1 = value,
            Err(place) => self.values.insert(place, (name.into(), value)),
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&str, &T)> {
        self.values.iter().map(|(name, value)| (&**name, value))
    }

    // Those of these names, or every one; none where that leaves nothing.
    fn only(&self, names: &[&str], every_value: bool) -> Option<Self> {
        let kept = self.values.iter().filter(|(name, _)| every_value || names.contains(&&**name));
        let values: Vec<(Box<str>, T)> = kept.cloned().collect();
        (!values.is_empty()).then_some(Self { values })
    }
}

// A delta of one record as an intent, a prediction or a notice holds it in its scope: every member it came with, whatever the registry declares of it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordDelta {
    name: RecordName,
    born: Option<Born>,
    life: Option<Life>,
    registers: Option<NamedValues<Register>>,
    texts: Option<NamedValues<TextWrite>>,
    // What a command predicted of them, as it came: only a serial is drawn.
    serials: Option<Object>,
    // The members this build does not know.
    others: Vec<(Box<str>, Json)>,
    places: Vec<(Box<str>, OrderKey)>,
    touched: Vec<Reference>,
}

impl RecordDelta {
    const MEMBERS: [&str; 7] = ["born", "f", "id", "life", "t", "v", "x"];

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

        let life = match members.get("life") {
            Some(life) => Some(Life::decode(life).map_err(|error| error.within("life"))?),
            None => None,
        };
        let born = match members.get("born") {
            Some(born) => Some(Born::decode(born).map_err(|error| error.within("born"))?),
            None => None,
        };

        let mut registers = NamedValues::new(&[]);
        for (field, register) in Part::Registers.members(members)? {
            let register = Register::decode(register);
            registers.put(
                field,
                register.map_err(|error| error.within(&format!("f.{field}")))?,
            );
        }
        let mut texts = NamedValues::new(&[]);
        for (field, write) in Part::Texts.members(members)? {
            let write = TextWrite::decode(write);
            texts.put(
                field,
                write.map_err(|error| error.within(&format!("x.{field}")))?,
            );
        }
        Part::Serials.members(members)?;

        let has = |part: Part| members.get(part.name()).is_some();
        let others = members.members().iter();
        let others = others.filter(|(name, _)| !Self::MEMBERS.contains(&&**name));
        let delta = Self {
            name: RecordName::new(type_name, id),
            born,
            life,
            registers: Some(registers).filter(|_| has(Part::Registers)),
            texts: Some(texts).filter(|_| has(Part::Texts)),
            serials: members.get(Part::Serials.name()).and_then(Json::as_object).cloned(),
            others: others.cloned().collect(),
            places: Vec::new(),
            touched: Vec::new(),
        };
        Ok(delta.in_scope(registry, scope))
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
        let delta = Self {
            name,
            born,
            life,
            registers: (!registers.is_empty()).then(|| NamedValues::new(registers)),
            texts: (!texts.is_empty()).then(|| NamedValues::new(texts)),
            serials: None,
            others: Vec::new(),
            places: Vec::new(),
            touched: Vec::new(),
        };
        delta.in_scope(registry, scope)
    }

    // A delta where an entry's canonical text goes on with one, read without a tree; its scope stands behind it there. None of any other, which `decode` reads or refuses.
    fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        text.sign(b'{')?;
        let born = match text.member("born") {
            Some(()) => Some(Born::read(text)?),
            None => None,
        };
        let registers = match text.member(Part::Registers.name()) {
            Some(()) => Some(NamedValues::read(text, Register::read)?),
            None => None,
        };
        text.member("id")?;
        let id = RecordId::read(text)?;
        let life = match text.member("life") {
            Some(()) => Some(Life::read(text)?),
            None => None,
        };
        text.member("t")?;
        let type_name = text.plain_text()?;
        let serials = match text.member(Part::Serials.name()) {
            Some(()) => Some(text.value()?.as_object()?.clone()),
            None => None,
        };
        let texts = match text.member(Part::Texts.name()) {
            Some(()) => Some(NamedValues::read(text, TextWrite::read)?),
            None => None,
        };
        text.sign(b'}')?;

        Some(Self {
            name: RecordName::new(type_name, id),
            born,
            life,
            registers,
            texts,
            serials,
            others: Vec::new(),
            places: Vec::new(),
            touched: Vec::new(),
        })
    }

    // The delta with the serials a command predicts for its record. A serial names no record and places none, so what the delta touches stands.
    pub fn with_serials(self, serials: &[(&str, Serial)]) -> Self {
        if serials.is_empty() {
            return self;
        }

        let numbers = serials.iter().fold(ObjectBuilder::new(), |numbers, (field, serial)| {
            numbers.count(field, serial.get())
        });
        Self {
            serials: numbers.object().as_object().cloned(),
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
        let mut fields = Vec::new();
        let mut texts = Vec::new();
        for slot in slots {
            match slot {
                Slot::Field(field) => fields.push(&**field),
                Slot::Text(field) => texts.push(&**field),
                Slot::Born | Slot::Life => {}
            }
        }

        let registers = self.registers.as_ref();
        let written = self.texts.as_ref();
        let delta = Self {
            name: self.name.clone(),
            born: self.born,
            life: self.life.filter(|_| slots.contains(&&Slot::Life)),
            registers: registers.and_then(|registers| registers.only(&fields, every_value)),
            texts: written.and_then(|written| written.only(&texts, every_value)),
            serials: None,
            others: Vec::new(),
            places: Vec::new(),
            touched: Vec::new(),
        };
        delta.in_scope(registry, scope)
    }

    // The delta as its scope holds it: with every record it touches there, and the place each order field it writes takes in its list.
    fn in_scope(self, registry: &Registry, scope: &ScopeRef) -> Self {
        // A type the registry does not declare is kept and pushed as it was committed: it touches nothing but itself and writes no place.
        let declared = registry.type_decl(self.name.type_name());
        let registers = self.registers.iter().flat_map(NamedValues::iter);
        let places = registers.filter_map(|(field, register)| {
            let field = declared?.field(field)?;
            let place = OrderKey::placed(field, register.value())?;
            Some((Box::from(field.name()), place))
        });

        Self {
            places: places.collect(),
            touched: Reference::touched(registry, scope, &self.name, &self),
            ..self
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
        self.life
    }

    // The birth it carries, where it carries one: a record made alive at its born is one the delta creates.
    pub fn born(&self) -> Option<Born> {
        self.born
    }

    // Each register it writes, by its field's name.
    pub fn registers(&self) -> impl Iterator<Item = (&str, &Register)> {
        self.registers.iter().flat_map(NamedValues::iter)
    }

    // The texts it edits, each under the name it was written by.
    pub fn texts(&self) -> impl Iterator<Item = (&str, &TextWrite)> {
        self.texts.iter().flat_map(NamedValues::iter)
    }

    // The serials a command predicted for it, each under the name it was written by.
    pub fn serials(&self) -> impl Iterator<Item = (&str, Serial)> {
        let predicted = self.serials.iter().flat_map(Object::members);
        predicted.filter_map(|(name, serial)| Some((&**name, Serial::parse(serial)?)))
    }

    // The stamps of its life, its born and its registers. A text is edited under its entry's own, and a serial bears none.
    pub fn stamps(&self) -> Vec<Stamp> {
        let life = self.life.map(|life| life.stamp());
        let born = self.born.map(Born::stamp);
        let registers = self.registers().map(|(_, register)| register.stamp());

        life.into_iter().chain(born).chain(registers).collect()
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

        let mut lattices = Lattices::new(type_decl);
        if let Some(life) = self.life {
            let stamp = accepted_stamp(Slot::Life, life.stamp());
            lattices.put_life(Life::new(life.state(), stamp)).ok();
        }
        if let Some(born) = self.born {
            let stamp = accepted_stamp(Slot::Born, born.stamp());
            lattices.put_born(Born::new(stamp)).ok();
        }
        for (name, register) in self.registers() {
            let Some(field) = type_decl.field(name) else {
                continue;
            };

            let stamp = match accepted {
                [] => register.stamp(),
                [_, ..] => accepted_stamp(Slot::Field(name.into()), register.stamp()),
            };
            lattices.put_register(field, register.clone().with_stamp(stamp)).ok();
        }

        let mut declared = Delta::new(lattices);
        for (name, write) in self.texts() {
            if let Some(field) = type_decl.field(name) {
                declared.put_text(field, write.clone()).ok();
            }
        }

        declared
    }

    // The stamp a slot of it bears; none where it writes none there, and none of a text, which bears its entry's own.
    pub fn stamp(&self, slot: &Slot) -> Option<Stamp> {
        match slot {
            Slot::Born => self.born.map(Born::stamp),
            Slot::Life => self.life.map(|life| life.stamp()),
            Slot::Field(field) => self.registers.as_ref()?.get(field).map(Register::stamp),
            Slot::Text(_) => None,
        }
    }

    // Its life and each register it writes, where that bears a stamp no older than `since`: what an entry of that stamp wrote itself. An older one is a life a keyed put carries as it stood.
    pub fn slots_since(&self, since: &Stamp) -> Vec<Slot> {
        let fields = self.registers().map(|(field, _)| Slot::Field(field.into()));

        let slots = [Slot::Life].into_iter().chain(fields);
        slots.filter(|slot| self.stamp(slot).is_some_and(|stamp| stamp >= *since)).collect()
    }

    // Whether it makes its record: alive from the stamp it is born at.
    pub fn creates(&self) -> bool {
        let life = self.life.filter(Life::is_alive);
        life.is_some_and(|life| self.stamp(&Slot::Born) == Some(life.stamp()))
    }

    // The delta with a slot it writes at another stamp, its value as it was. One that writes nothing there stands. A stamp names no record and places none, so what the delta touches stands with it.
    pub fn restamped(mut self, slot: &Slot, stamp: Stamp) -> Self {
        match slot {
            Slot::Born => self.born = self.born.map(|_| Born::new(stamp)),
            Slot::Life => self.life = self.life.map(|life| Life::new(life.state(), stamp)),
            Slot::Field(field) => {
                let registers = self.registers.as_mut();
                if let Some(register) = registers.and_then(|registers| registers.get_mut(field)) {
                    *register = register.clone().with_stamp(stamp);
                }
            }
            Slot::Text(_) => {}
        }

        self
    }

    // The delta with each text it edits based on that text itself, in place of the revision its server no longer has. A text with no base kept stands.
    pub fn with_text_bases(mut self, base_texts: &BTreeMap<Box<str>, Json>) -> Self {
        for (field, text) in base_texts {
            let write = self.texts.as_mut().and_then(|texts| texts.get_mut(field));
            if let (Some(write), Some(text)) = (write, text.as_str()) {
                *write = TextWrite::new(write.text(), TextBase::Text(text.into()));
            }
        }

        self
    }

    // Whether a string or a member's name of it holds U+0000, which no store and no wire takes.
    pub fn holds_nul(&self) -> bool {
        self.to_json().holds_nul()
    }

    // The delta as a write map renames it: its record, each record it names and the scope it stands in.
    pub fn renamed(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        map: &RecordMap,
    ) -> Result<Self, RecordError> {
        let written = self.to_json();
        let renamed = match registry.type_decl(self.name.type_name()) {
            Some(declared) => Traversal::new(registry, declared).renamed(scope, &written, map),
            None => written,
        };
        Self::decode(registry, &map.scope(scope), &renamed)
    }

    // The delta as the one that makes its record, alive and born at a stamp.
    pub fn born_at(self, stamp: Stamp) -> Self {
        Self {
            born: Some(Born::new(stamp)),
            life: Some(Life::new(LifeState::Alive, stamp)),
            ..self
        }
    }

    // The delta with these values beside its own, which stand where it has them.
    pub fn with_registers_beneath(mut self, beneath: &[(Box<str>, Register)]) -> Self {
        let registers = self.registers.get_or_insert(NamedValues::new(&[]));
        for (field, register) in beneath {
            if registers.get(field).is_none() {
                registers.put(field, register.clone());
            }
        }

        self
    }

    // The delta as it was committed, which is what a push carries.
    pub fn to_json(&self) -> Json {
        let mut written = ObjectBuilder::new()
            .str("t", self.name.type_name())
            .json("id", self.name.id().to_json());
        if let Some(born) = self.born {
            written = written.json("born", born.to_json());
        }
        if let Some(life) = self.life {
            written = written.json("life", life.to_json());
        }
        if let Some(registers) = &self.registers {
            let fields = registers.iter().fold(ObjectBuilder::new(), |fields, (name, register)| {
                fields.json(name, register.to_json())
            });
            written = written.json(Part::Registers.name(), fields.object());
        }
        if let Some(texts) = &self.texts {
            let writes = texts.iter().fold(ObjectBuilder::new(), |writes, (name, write)| {
                writes.json(name, write.to_json())
            });
            written = written.json(Part::Texts.name(), writes.object());
        }
        if let Some(serials) = &self.serials {
            written = written.json(Part::Serials.name(), Json::Object(serials.clone()));
        }
        let others = self.others.iter();
        let written = others.fold(written, |written, (name, member)| {
            written.json(name, member.clone())
        });

        written.object()
    }
}

impl Holder for RecordDelta {
    fn value(&self, root: Root<'_>) -> Option<Cow<'_, Json>> {
        match root {
            Root::Id => Some(Cow::Owned(self.name.id().to_json())),
            Root::IdPart(index) => {
                let part = self.name.id().to_json().as_array()?.get(index).cloned();
                part.map(Cow::Owned)
            }
            Root::Field(name) => {
                let register = self.registers.as_ref()?.get(name)?;
                Some(Cow::Borrowed(register.value()))
            }
            Root::Arguments => None,
        }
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

    // An intent of deltas alone, as almost every one is, where an entry's canonical text goes on with it. None of any other, which `decode` reads or refuses.
    pub fn read(registry: &Registry, text: &mut CanonicalWalk<'_>) -> Option<Self> {
        let mut written = Vec::new();
        text.sign(b'{')?;
        text.member("d")?;
        text.sign(b'[')?;
        while text.sign(b']').is_none() {
            if !written.is_empty() {
                text.sign(b',')?;
            }
            written.push(RecordDelta::read(text)?);
        }
        text.member("gestureId")?;
        let gesture = GestureId::new(text.plain_text()?);
        text.member("scope")?;
        let scope = ScopeRef::new(text.plain_text()?).ok()?;
        text.sign(b'}')?;

        let deltas = written.into_iter().map(|delta| delta.in_scope(registry, &scope)).collect();
        Some(Self {
            scope,
            gesture,
            deltas: Some(deltas),
            guards: None,
            cmd: None,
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
