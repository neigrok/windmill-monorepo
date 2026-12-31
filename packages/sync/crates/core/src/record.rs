use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::declarations::fields::{FieldDecl, FieldKind};
use crate::declarations::registry::Registry;
use crate::declarations::types::{TypeDecl, Visibility};
use crate::errors::{RecordError, RecordFault};
use crate::id::{FieldId, RecordId};
use crate::jcs::{ArrayWriter, Canonical, ObjectWriter, OpenText};
use crate::json::{CanonicalWalk, Json, Object};
use crate::order_key::OrderKey;
use crate::seq::{Seq, Serial};
use crate::stamp::{ServerStamp, Stamp};
use crate::text::tokens::Token;

// An object's members against the names it may hold: any other name refuses it.
pub struct ObjectMembers<'j> {
    object: &'j Object,
}

impl<'j> ObjectMembers<'j> {
    pub fn new(value: &'j Json, names: &[&str]) -> Result<Self, RecordError> {
        let Some(object) = value.as_object() else {
            return Err(RecordError::new("", RecordFault::NotAnObject(value.kind())));
        };

        if object.members().iter().any(|(name, _)| !names.contains(&&**name)) {
            return Err(RecordError::new("", RecordFault::UnknownMember));
        }

        Ok(Self { object })
    }

    pub fn get(&self, name: &str) -> Option<&'j Json> {
        self.object.get(name)
    }

    pub fn required(&self, name: &'static str) -> Result<&'j Json, RecordError> {
        let missing = || RecordError::new("", RecordFault::MissingMember(name));
        self.object.get(name).ok_or_else(missing)
    }

    pub fn object(&self) -> &'j Object {
        self.object
    }
}

// Values in a sorted vector, keyed by the ids of fields of the one declaration that holds them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fields<T> {
    entries: Vec<(FieldId, T)>,
}

impl<T> Fields<T> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    // Room for so many values from the start, since a row's are read one after another.
    pub fn with_room(values: usize) -> Self {
        Self {
            entries: Vec::with_capacity(values),
        }
    }

    // The value of a field, none for one these values lack, another type's included; another registry's stops the read.
    pub fn get(&self, declared: &TypeDecl, field: &FieldDecl) -> Option<&T> {
        // A part answering another registry than it reads by, or a caller holding two, stops here; admission counts it a fault.
        if let Err(foreign) = declared.check_registry(field) {
            panic!(
                "{foreign}: a product part answered its registry falsely, or its caller holds two registries"
            );
        }

        let found = self.entries.binary_search_by_key(&field.id(), |(held, _)| *held).ok()?;
        self.entries.get(found).map(|(_, value)| value)
    }

    // The caller has checked that the declaration holding these values declares the field.
    pub fn insert(&mut self, field: FieldId, value: T) {
        match self.entries.binary_search_by_key(&field, |(held, _)| *held) {
            Ok(found) => self.entries[found] = (field, value),
            Err(at) => self.entries.insert(at, (field, value)),
        }
    }

    // Each value with its field, in field id order.
    pub fn iter<'f>(
        &'f self,
        declared: &'f TypeDecl,
    ) -> impl Iterator<Item = (&'f FieldDecl, &'f T)> {
        self.entries.iter().map(move |(id, value)| {
            let Some(field) = declared.field_by_id(*id) else {
                unreachable!("a value is held only for a field its declaration declares");
            };
            (field, value)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

// The member of a row that carries a field, by the field's kind: f, x or v.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Registers,
    Texts,
    Serials,
}

impl Part {
    pub const ALL: [Self; 3] = [Self::Registers, Self::Texts, Self::Serials];

    pub fn new(kind: &FieldKind) -> Self {
        match kind {
            FieldKind::Lww
            | FieldKind::Ranked(_)
            | FieldKind::Fww
            | FieldKind::Const
            | FieldKind::Time => Self::Registers,
            FieldKind::Text => Self::Texts,
            FieldKind::Serial(_) => Self::Serials,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Registers => "f",
            Self::Texts => "x",
            Self::Serials => "v",
        }
    }

    // The fields a record or a delta carries in this part, none when the part is absent.
    pub fn members(self, record: &Object) -> Result<&[(Box<str>, Json)], RecordError> {
        let Some(part) = record.get(self.name()) else {
            return Ok(&[]);
        };
        let Some(part) = part.as_object() else {
            return Err(RecordError::new(
                self.name(),
                RecordFault::NotAnObject(part.kind()),
            ));
        };

        Ok(part.members())
    }

    // A field this part carries passes; a field of another kind is refused.
    pub fn check(self, field: &FieldDecl) -> Result<(), RecordError> {
        if Self::new(field.kind()) != self {
            let fault = RecordFault::WrongPart {
                kind: field.kind().name(),
                part: self.name(),
            };
            return Err(RecordError::new("", fault));
        }

        Ok(())
    }
}

// A lattice field's `[value, stamp]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Register {
    value: Json,
    stamp: Stamp,
}

impl Register {
    pub fn new(value: Json, stamp: Stamp) -> Self {
        Self { value, stamp }
    }

    // The shape only: which field may hold it is Lattices::put_register's to check.
    pub fn decode(register: &Json) -> Result<Self, RecordError> {
        let Some([value, stamp]) = register.as_array() else {
            let fault = RecordFault::NotARegister(register.kind());
            return Err(RecordError::new("", fault));
        };

        let stamp = Stamp::decode(stamp)
            .map_err(|error| RecordError::new("", RecordFault::Stamp(error)))?;

        Ok(Self::new(value.clone(), stamp))
    }

    // The register that `write` wrote.
    pub fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        text.sign(b'[')?;
        let value = text.value()?;
        text.sign(b',')?;
        let stamp = Stamp::read(text)?;
        text.sign(b']')?;

        Some(Self::new(value, stamp))
    }

    pub fn value(&self) -> &Json {
        &self.value
    }

    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    pub fn with_stamp(self, stamp: Stamp) -> Self {
        Self { stamp, ..self }
    }

    // Equal values tie, and others order by the bytes of their canonical texts.
    pub fn compare_values(&self, other: &Self) -> Ordering {
        if self.value == other.value {
            return Ordering::Equal;
        }

        Canonical::compare(&self.value, &other.value)
    }

    pub fn to_json(&self) -> Json {
        Json::Array(Box::new([self.value.clone(), self.stamp.to_json()]))
    }

    // `[value, stamp]`, into the array a part opened for it.
    pub fn write(&self, mut register: ArrayWriter<'_>) {
        register.json(&self.value);
        register.stamp(self.stamp);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifeState {
    Alive,
    Dead,
}

impl LifeState {
    // A record without a life, as every record of a type without life is, is alive.
    pub fn new(life: Option<&Life>) -> Self {
        match life {
            Some(life) => life.state(),
            None => Self::Alive,
        }
    }

    pub fn decode(state: &Json) -> Result<Self, RecordError> {
        let fault = || RecordError::new("", RecordFault::NotALifeState(state.kind()));
        state.as_str().and_then(Self::named).ok_or_else(fault)
    }

    fn named(name: &str) -> Option<Self> {
        match name {
            "alive" => Some(Self::Alive),
            "dead" => Some(Self::Dead),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Alive => "alive",
            Self::Dead => "dead",
        }
    }
}

// A record's `[state, stamp]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Life {
    state: LifeState,
    stamp: Stamp,
}

impl Life {
    pub fn new(state: LifeState, stamp: Stamp) -> Self {
        Self { state, stamp }
    }

    pub fn decode(life: &Json) -> Result<Self, RecordError> {
        let Some([state, stamp]) = life.as_array() else {
            return Err(RecordError::new("", RecordFault::NotALife(life.kind())));
        };

        let state = LifeState::decode(state)?;
        let stamp = Stamp::decode(stamp)
            .map_err(|error| RecordError::new("", RecordFault::Stamp(error)))?;

        Ok(Self::new(state, stamp))
    }

    // The life that `write` wrote.
    pub fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        text.sign(b'[')?;
        let state = LifeState::named(text.plain_text()?)?;
        text.sign(b',')?;
        let stamp = Stamp::read(text)?;
        text.sign(b']')?;

        Some(Self::new(state, stamp))
    }

    pub fn state(&self) -> LifeState {
        self.state
    }

    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    pub fn is_alive(&self) -> bool {
        self.state == LifeState::Alive
    }

    pub fn to_json(&self) -> Json {
        let state = Json::String(self.state.name().into());
        Json::Array(Box::new([state, self.stamp.to_json()]))
    }

    // `[state, stamp]`, into the array a record opened for it.
    pub fn write(&self, mut life: ArrayWriter<'_>) {
        life.str(self.state.name());
        life.stamp(self.stamp);
    }
}

// A record's born stamp: when its identity was minted or derived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Born(Stamp);

impl Born {
    pub fn new(stamp: Stamp) -> Self {
        Self(stamp)
    }

    pub fn decode(born: &Json) -> Result<Self, RecordError> {
        let stamp =
            Stamp::decode(born).map_err(|error| RecordError::new("", RecordFault::Stamp(error)))?;

        Ok(Self::new(stamp))
    }

    // A birth where a canonical text goes on with one.
    pub fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        Stamp::read(text).map(Self::new)
    }

    pub fn stamp(self) -> Stamp {
        self.0
    }

    pub fn to_json(self) -> Json {
        self.0.to_json()
    }
}

// A text field's stored value: the whole text, its head rev and whether a merge marked it.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    text: Box<str>,
    rev: Seq,
    merged: bool,
}

impl Text {
    const MEMBERS: [&str; 3] = ["merged", "rev", "text"];

    pub fn new(text: &str, rev: Seq, merged: bool) -> Self {
        Self {
            text: text.into(),
            rev,
            merged,
        }
    }

    pub fn decode(value: &Json) -> Result<Self, RecordError> {
        let members = ObjectMembers::new(value, &Self::MEMBERS)?;

        let text = members.required("text")?;
        let Some(text) = text.as_str() else {
            return Err(RecordError::new(
                "text",
                RecordFault::NotAString(text.kind()),
            ));
        };

        let rev = members.required("rev")?;
        let Some(rev) = Seq::parse(rev) else {
            return Err(RecordError::new("rev", RecordFault::NotASeq(rev.kind())));
        };

        let merged = members.required("merged")?;
        let Some(merged) = merged.as_bool() else {
            return Err(RecordError::new(
                "merged",
                RecordFault::NotABool(merged.kind()),
            ));
        };

        Ok(Self::new(text, rev, merged))
    }

    // The text that `write` wrote.
    fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        text.sign(b'{')?;
        text.member("merged")?;
        let merged = text.flag()?;
        text.member("rev")?;
        let rev = Seq::new(text.count()?)?;
        text.member("text")?;
        let whole = text.text()?;
        text.sign(b'}')?;

        Some(Self {
            text: whole,
            rev,
            merged,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn rev(&self) -> Seq {
        self.rev
    }

    pub fn merged(&self) -> bool {
        self.merged
    }

    // `{merged, rev, text}`, into the object a part opened for it.
    pub fn write(&self, mut text: ObjectWriter<&mut OpenText>) {
        text.bool("merged", self.merged);
        text.count("rev", self.rev.get());
        text.str("text", &self.text);
    }
}

// What joins in a record or a delta of one declaration: its life, its born and its registers.
#[derive(Clone, Debug, PartialEq)]
pub struct Lattices {
    type_decl: Arc<TypeDecl>,
    life: Option<Life>,
    born: Option<Born>,
    registers: Fields<Register>,
}

impl Lattices {
    pub fn new(type_decl: &Arc<TypeDecl>) -> Self {
        Self {
            type_decl: Arc::clone(type_decl),
            life: None,
            born: None,
            registers: Fields::new(),
        }
    }

    // Life, born and f of a record or a delta; a field the type does not declare is the caller's.
    pub fn decode(
        type_decl: &Arc<TypeDecl>,
        members: &ObjectMembers<'_>,
    ) -> Result<Self, RecordError> {
        let mut lattices = Self::new(type_decl);

        if let Some(life) = members.get("life") {
            let life = Life::decode(life).and_then(|life| lattices.put_life(life));
            life.map_err(|error| error.within("life"))?;
        }

        if let Some(born) = members.get("born") {
            let born = Born::decode(born).and_then(|born| lattices.put_born(born));
            born.map_err(|error| error.within("born"))?;
        }

        let registers = Part::Registers.members(members.object())?;
        lattices.registers = Fields::with_room(registers.len());
        for (name, register) in registers {
            let Some(field) = type_decl.field(name) else {
                continue;
            };

            let register = Register::decode(register)
                .and_then(|register| lattices.put_register(field, register));
            register.map_err(|error| error.within(&format!("f.{name}")))?;
        }

        Ok(lattices)
    }

    // Each `put` leaves the lattices as they are where it refuses.
    pub fn put_life(&mut self, life: Life) -> Result<(), RecordError> {
        if !self.type_decl.life() {
            let fault = RecordFault::LifeOnLifelessType(self.type_decl.name().into());
            return Err(RecordError::new("", fault));
        }

        self.life = Some(life);
        Ok(())
    }

    pub fn put_born(&mut self, born: Born) -> Result<(), RecordError> {
        if !self.type_decl.identity().is_born() {
            let fault = RecordFault::BornOnUnbornType(self.type_decl.name().into());
            return Err(RecordError::new("", fault));
        }

        self.born = Some(born);
        Ok(())
    }

    // A register of this declaration's own lattice field; a ranked field's holds a ranked value.
    pub fn put_register(
        &mut self,
        field: &FieldDecl,
        register: Register,
    ) -> Result<(), RecordError> {
        self.type_decl.check_own(field)?;
        Part::Registers.check(field)?;

        match field.kind() {
            FieldKind::Ranked(ranks) => {
                let ranked =
                    register.value().as_str().is_some_and(|value| ranks.contains_key(value));
                if !ranked {
                    let fault = RecordFault::NotRanked(register.value().kind());
                    return Err(RecordError::new("", fault));
                }
            }
            FieldKind::Lww
            | FieldKind::Fww
            | FieldKind::Const
            | FieldKind::Time
            | FieldKind::Serial(_)
            | FieldKind::Text => {}
        }

        self.registers.insert(field.id(), register);
        Ok(())
    }

    pub fn with_life(mut self, life: Life) -> Result<Self, RecordError> {
        self.put_life(life)?;
        Ok(self)
    }

    pub fn with_born(mut self, born: Born) -> Result<Self, RecordError> {
        self.put_born(born)?;
        Ok(self)
    }

    pub fn with_register(
        mut self,
        field: &FieldDecl,
        register: Register,
    ) -> Result<Self, RecordError> {
        self.put_register(field, register)?;
        Ok(self)
    }

    // The parts a join won over these lattices, which came from lattices of this same declaration.
    pub(crate) fn with_joined(
        mut self,
        life: Option<&Life>,
        born: Option<&Born>,
        registers: &Fields<&Register>,
    ) -> Self {
        if let Some(life) = life {
            self.life = Some(*life);
        }

        if let Some(born) = born {
            self.born = Some(*born);
        }

        for (field, register) in registers.iter(&self.type_decl) {
            self.registers.insert(field.id(), (*register).clone());
        }

        self
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub fn life(&self) -> Option<&Life> {
        self.life.as_ref()
    }

    pub fn born(&self) -> Option<&Born> {
        self.born.as_ref()
    }

    pub fn register(&self, field: &FieldDecl) -> Option<&Register> {
        self.registers.get(&self.type_decl, field)
    }

    pub fn registers(&self) -> impl Iterator<Item = (&FieldDecl, &Register)> {
        self.registers.iter(&self.type_decl)
    }

    // The place the record takes in each list of its type: an order field with the key it holds.
    pub fn places(&self) -> impl Iterator<Item = (&FieldDecl, OrderKey)> {
        self.registers().filter_map(|(field, register)| {
            Some((field, OrderKey::placed(field, register.value())?))
        })
    }
}

// What a part member holds: a declared field's value, or one kept as received.
pub enum PartValue<'r> {
    Register(&'r Register),
    Text(&'r Text),
    Serial(Serial),
    Kept(&'r Json),
}

// One member of a record's part as it is written: its name and its value.
pub struct PartMember<'r> {
    name: &'r str,
    value: PartValue<'r>,
}

impl<'r> PartMember<'r> {
    pub fn new(name: &'r str, value: PartValue<'r>) -> Self {
        Self { name, value }
    }

    pub fn name(&self) -> &'r str {
        self.name
    }

    pub fn value(&self) -> &PartValue<'r> {
        &self.value
    }

    pub fn write(&self, part: &mut ObjectWriter<&mut OpenText>) {
        match &self.value {
            PartValue::Register(register) => register.write(part.array(self.name)),
            PartValue::Text(text) => text.write(part.object(self.name)),
            PartValue::Serial(serial) => part.count(self.name, serial.get()),
            PartValue::Kept(value) => part.json(self.name, value),
        }
    }
}

// A record of one declaration: what joins, its texts and serials, and its undeclared fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    lattices: Lattices,
    texts: Fields<Text>,
    serials: Fields<Serial>,
    undeclared: BTreeMap<Part, Vec<(Box<str>, Json)>>,
}

impl Record {
    // A record decodes from a row's JSON. t, id, seq, rc and ru are the row's place, read by Row.
    pub const MEMBERS: [&str; 10] = ["t", "id", "life", "born", "f", "x", "v", "seq", "rc", "ru"];

    // A record of what joins alone, its declaration the lattices'.
    pub fn new(lattices: Lattices) -> Self {
        Self {
            lattices,
            texts: Fields::new(),
            serials: Fields::new(),
            undeclared: BTreeMap::new(),
        }
    }

    pub fn decode(type_decl: &Arc<TypeDecl>, record: &Json) -> Result<Self, RecordError> {
        let members = ObjectMembers::new(record, &Self::MEMBERS)?;
        let empty = Part::ALL.into_iter().find(|part| {
            let values = members.get(part.name()).and_then(Json::as_object);
            values.is_some_and(|values| values.members().is_empty())
        });
        if let Some(part) = empty {
            return Err(RecordError::new("", RecordFault::EmptyPart(part.name())));
        }

        let lattices = Lattices::decode(type_decl, &members)?;

        let written = Part::Texts.members(members.object())?;
        let mut texts = Fields::with_room(written.len());
        for (name, text) in written {
            let Some(field) = type_decl.field(name) else {
                continue;
            };

            let text = Part::Texts.check(field).and_then(|()| Text::decode(text));
            let text = text.map_err(|error| error.within(&format!("x.{name}")))?;
            texts.insert(field.id(), text);
        }

        let written = Part::Serials.members(members.object())?;
        let mut serials = Fields::with_room(written.len());
        for (name, serial) in written {
            let Some(field) = type_decl.field(name) else {
                continue;
            };

            Part::Serials.check(field).map_err(|error| error.within(&format!("v.{name}")))?;
            let Some(serial) = Serial::parse(serial) else {
                let fault = RecordFault::NotASerial(serial.kind());
                return Err(RecordError::new(&format!("v.{name}"), fault));
            };
            serials.insert(field.id(), serial);
        }

        let mut undeclared = BTreeMap::new();
        for part in Part::ALL {
            let values = part.members(members.object())?;
            // As many read as written is all of them, which is a row of every registry but a newer one's.
            let read = match part {
                Part::Registers => lattices.registers.len(),
                Part::Texts => texts.len(),
                Part::Serials => serials.len(),
            };
            if read == values.len() {
                continue;
            }

            let kept: Vec<(Box<str>, Json)> = values
                .iter()
                .filter(|(name, _)| type_decl.field(name).is_none())
                .cloned()
                .collect();
            undeclared.insert(part, kept);
        }

        Ok(Self {
            lattices,
            texts,
            serials,
            undeclared,
        })
    }

    // The parts a join won over this record's lattices, from a delta of this same declaration.
    pub(crate) fn with_joined(
        self,
        life: Option<&Life>,
        born: Option<&Born>,
        registers: &Fields<&Register>,
    ) -> Self {
        Self {
            lattices: self.lattices.with_joined(life, born, registers),
            ..self
        }
    }

    // A text of one of the record's own text fields, in place of the one it held.
    pub fn put_text(&mut self, field: &FieldDecl, text: Text) -> Result<(), RecordError> {
        self.type_decl().check_own(field)?;
        Part::Texts.check(field)?;

        self.texts.insert(field.id(), text);
        Ok(())
    }

    pub fn with_text(mut self, field: &FieldDecl, text: Text) -> Result<Self, RecordError> {
        self.put_text(field, text)?;
        Ok(self)
    }

    // A serial of one of the record's own serial fields, in place of the one it held.
    pub fn put_serial(&mut self, field: &FieldDecl, serial: Serial) -> Result<(), RecordError> {
        self.type_decl().check_own(field)?;
        Part::Serials.check(field)?;

        self.serials.insert(field.id(), serial);
        Ok(())
    }

    pub fn with_serial(mut self, field: &FieldDecl, serial: Serial) -> Result<Self, RecordError> {
        self.put_serial(field, serial)?;
        Ok(self)
    }

    // G1: what a dead record of a type that cannot revive keeps, its life and its born alone.
    pub fn without_fields(self) -> Self {
        let mut lattices = Lattices::new(self.type_decl());
        lattices.life = self.lattices.life;
        lattices.born = self.lattices.born;

        Self::new(lattices)
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        self.lattices.type_decl()
    }

    pub fn lattices(&self) -> &Lattices {
        &self.lattices
    }

    pub fn text(&self, field: &FieldDecl) -> Option<&Text> {
        self.texts.get(self.type_decl(), field)
    }

    pub fn texts(&self) -> impl Iterator<Item = (&FieldDecl, &Text)> {
        self.texts.iter(self.type_decl())
    }

    pub fn serial(&self, field: &FieldDecl) -> Option<Serial> {
        self.serials.get(self.type_decl(), field).copied()
    }

    // A value of a part under a name its type does not declare, kept as received.
    pub fn undeclared(&self, part: Part, name: &str) -> Option<&Json> {
        let mut kept = self.undeclared.get(&part)?.iter();
        kept.find(|(kept, _)| **kept == *name).map(|(_, value)| value)
    }

    // Every field the record holds under a name its type does not declare, with the part it stands in.
    pub fn undeclared_fields(&self) -> impl Iterator<Item = (Part, &str)> {
        self.undeclared
            .iter()
            .flat_map(|(part, kept)| kept.iter().map(|(name, _)| (*part, &**name)))
    }

    pub fn is_alive(&self) -> bool {
        LifeState::new(self.lattices.life()) == LifeState::Alive
    }

    // Whether both hold the same values. A text head's rev is no value: one rewritten alone is no change.
    pub fn same_values(&self, other: &Self) -> bool {
        let texts = self.texts().map(|(field, text)| (field.id(), text.text(), text.merged()));
        let others = other.texts().map(|(field, text)| (field.id(), text.text(), text.merged()));

        self.lattices == other.lattices
            && self.serials == other.serials
            && self.undeclared == other.undeclared
            && texts.eq(others)
    }

    // An alive record's set serials, each with its group's next values; a dead record holds none.
    pub fn peer_serials(&self) -> Vec<PeerSerial> {
        if !self.is_alive() {
            return Vec::new();
        }

        let mut peers = Vec::new();
        for field in self.type_decl().serial_fields() {
            let Some(serial) = self.serial(field) else {
                continue;
            };
            peers.push(PeerSerial::new(field.id(), self.serial_next(field), serial));
        }
        peers
    }

    // A type visible while holding counts any register or text, undeclared names' too, so no field list says otherwise. One with life is visible only while it holds a life that is alive: a view may draw a record without one.
    pub fn is_visible(&self) -> bool {
        match self.type_decl().visibility() {
            Visibility::Always => true,
            Visibility::WhileAlive => self.lattices.life().is_some_and(Life::is_alive),
            Visibility::WhileHolding => {
                let keeps = |part| self.undeclared.contains_key(&part);
                !self.lattices.registers.is_empty()
                    || !self.texts.is_empty()
                    || keeps(Part::Registers)
                    || keeps(Part::Texts)
            }
            Visibility::WhileSet(fields) => {
                let fields = fields.iter().filter_map(|id| self.type_decl().field_by_id(*id));
                fields.into_iter().any(|field| self.is_set(field))
            }
        }
    }

    // Whether a field holds a value other than null or "", a text one with a non-whitespace character.
    pub fn is_set(&self, field: &FieldDecl) -> bool {
        match (self.text(field), self.lattices.register(field)) {
            (Some(text), _) => !Token::is_blank(text.text()),
            (None, Some(register)) => {
                !matches!(register.value(), Json::Null) && register.value().as_str() != Some("")
            }
            (None, None) => false,
        }
    }

    // The id its parent field names, while the field holds one.
    pub fn parent(&self) -> Option<RecordId> {
        let field = self.type_decl().parent()?;
        let register = self.lattices.register(field)?;
        RecordId::new(register.value()).ok()
    }

    // The id each findable ref names, by field, while alive: a null ref names nothing, and a dead record names none.
    pub fn refs(&self) -> BTreeMap<FieldId, RecordId> {
        if !self.is_alive() {
            return BTreeMap::new();
        }

        let mut refs = BTreeMap::new();
        for field in self.type_decl().fields().iter().filter(|field| field.is_findable()) {
            let Some(register) = self.lattices.register(field) else {
                continue;
            };
            if let Ok(named) = RecordId::new(register.value()) {
                refs.insert(field.id(), named);
            }
        }
        refs
    }

    // A serial's peer group: the JCS of `{serialNext field: value}`, an absent register left out.
    pub fn serial_next(&self, serial: &FieldDecl) -> Canonical {
        let next: &[FieldId] = match serial.kind() {
            FieldKind::Serial(next) => next,
            FieldKind::Lww
            | FieldKind::Ranked(_)
            | FieldKind::Fww
            | FieldKind::Const
            | FieldKind::Time
            | FieldKind::Text => &[],
        };

        let mut values = BTreeMap::new();
        for field_id in next {
            let Some(field) = self.type_decl().field_by_id(*field_id) else {
                unreachable!("a serialNext field is a field of the serial's type");
            };
            let Some(register) = self.lattices.register(field) else {
                continue;
            };
            values.insert(Box::from(field.name()), register.value().clone());
        }
        Canonical::new(&Json::Object(Object::new(values)))
    }

    // The greatest stamp the server wrote into the record: its life, its born or a register.
    pub fn latest_server_stamp(&self) -> Option<ServerStamp> {
        let life = self.lattices.life().map(Life::stamp);
        let born = self.lattices.born().map(|born| born.stamp());
        let registers = self.lattices.registers().map(|(_, register)| register.stamp());
        let stamps = life.into_iter().chain(born).chain(registers);
        stamps.filter_map(ServerStamp::new).max()
    }

    // Whether the record opens its tree: none when its type is not the one holding the registry's opener field.
    pub fn opens(&self, registry: &Registry) -> Option<bool> {
        let opener = registry.opener()?;
        // A part answering another registry than it reads by, or a caller holding two, stops here; admission counts it a fault.
        if let Err(foreign) = self.type_decl().check_registry(opener) {
            panic!(
                "{foreign}: a product part answered its registry falsely, or its caller holds two registries"
            );
        }

        if opener.owner() != self.type_decl().id() {
            return None;
        }

        let value = self.lattices.register(opener).and_then(|register| register.value().as_str());
        let opening_values = opener.opens().unwrap_or_default();
        let opens =
            value.is_some_and(|value| opening_values.iter().any(|opening| **opening == *value));
        Some(opens)
    }

    // A part's members in jcs key order, declared fields and kept ones alike.
    pub fn part_members(&self, part: Part) -> Vec<PartMember<'_>> {
        let type_decl = self.type_decl();
        let mut members: Vec<PartMember<'_>> = match part {
            Part::Registers => self
                .lattices
                .registers()
                .map(|(field, register)| {
                    PartMember::new(field.name(), PartValue::Register(register))
                })
                .collect(),
            Part::Texts => self
                .texts
                .iter(type_decl)
                .map(|(field, text)| PartMember::new(field.name(), PartValue::Text(text)))
                .collect(),
            Part::Serials => self
                .serials
                .iter(type_decl)
                .map(|(field, serial)| PartMember::new(field.name(), PartValue::Serial(*serial)))
                .collect(),
        };

        let kept = self.undeclared.get(&part).map_or(&[][..], Vec::as_slice);
        members
            .extend(kept.iter().map(|(name, value)| PartMember::new(name, PartValue::Kept(value))));
        members.sort_by(|a, b| Object::compare_keys(a.name(), b.name()));
        members
    }

    // The life, the born or the part that stands next in a record's canonical text, or nothing where the text goes on with another member.
    pub fn read_life(&mut self, record: &mut CanonicalWalk<'_>) -> Option<()> {
        if record.member("life").is_none() {
            return Some(());
        }

        self.lattices.put_life(Life::read(record)?).ok()
    }

    pub fn read_born(&mut self, record: &mut CanonicalWalk<'_>) -> Option<()> {
        if record.member("born").is_none() {
            return Some(());
        }

        self.lattices.put_born(Born::read(record)?).ok()
    }

    // A part of declared fields alone, one at least.
    pub fn read_part(&mut self, part: Part, record: &mut CanonicalWalk<'_>) -> Option<()> {
        if record.member(part.name()).is_none() {
            return Some(());
        }

        let type_decl = Arc::clone(self.type_decl());
        let mut read = None;
        record.sign(b'{')?;
        while let Some(name) = record.next_member(read)? {
            let field = type_decl.field(name)?;
            match part {
                Part::Registers => self.lattices.put_register(field, Register::read(record)?),
                Part::Texts => self.put_text(field, Text::read(record)?),
                Part::Serials => self.put_serial(field, Serial::new(record.count()?)?),
            }
            .ok()?;
            read = Some(name);
        }

        read.map(|_| ())
    }

    pub fn write_life(&self, object: &mut ObjectWriter<OpenText>) {
        if let Some(life) = self.lattices.life() {
            life.write(object.array("life"));
        }
    }

    pub fn write_born(&self, object: &mut ObjectWriter<OpenText>) {
        if let Some(born) = self.lattices.born() {
            object.stamp("born", born.stamp());
        }
    }

    // A part that holds no member is left out.
    pub fn write_part(&self, part: Part, object: &mut ObjectWriter<OpenText>) {
        let members = self.part_members(part);
        if members.is_empty() {
            return;
        }

        let mut values = object.object(part.name());
        for member in &members {
            member.write(&mut values);
        }
    }

    // `{born?, f?, life?, v?, x?}`, each part when it holds a value.
    pub fn encode(&self) -> Canonical {
        let mut record = ObjectWriter::new();
        self.write_born(&mut record);
        self.write_part(Part::Registers, &mut record);
        self.write_life(&mut record);
        self.write_part(Part::Serials, &mut record);
        self.write_part(Part::Texts, &mut record);

        record.finish()
    }
}

// A serial a record holds as a peer of its group: the field, the group's next values, the serial.
#[derive(Clone, Debug, PartialEq)]
pub struct PeerSerial {
    field: FieldId,
    next: Canonical,
    serial: Serial,
}

impl PeerSerial {
    pub fn new(field: FieldId, next: Canonical, serial: Serial) -> Self {
        Self {
            field,
            next,
            serial,
        }
    }

    pub fn field(&self) -> FieldId {
        self.field
    }

    pub fn next(&self) -> &Canonical {
        &self.next
    }

    pub fn serial(&self) -> Serial {
        self.serial
    }
}

#[cfg(test)]
mod tests {
    use std::panic;

    use super::*;

    fn task_registry() -> Registry {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "task", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"],
                     "fields": {
                        "title": {"kind": "lww", "writer": "client"},
                        "stage": {"kind": "ranked", "writer": "client", "rank": {"draft": 0, "done": 1}},
                        "notes": {"kind": "text", "writer": "client", "unit": "bytes", "max": 100},
                        "number": {"kind": "serial", "writer": "server", "serialNext": ["title"]}
                     }},
                    {"type": "pin", "scope": "product:p", "identity": "keyed", "idPattern": "^p[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {"done": {"kind": "lww", "writer": "client"}}},
                    {"type": "label", "scope": "product:p", "identity": "keyed", "idPattern": "^l[0-9]$",
                     "life": false, "visibleWhen": ["name"], "origins": ["replica"],
                     "fields": {"name": {"kind": "lww", "writer": "client", "domain": {"type": "string"}}}}
                ]
            }"#,
        )
        .unwrap();

        Registry::load(&document).unwrap()
    }

    #[test]
    fn a_record_re_encodes_to_the_bytes_it_was_read_from_keeping_fields_its_type_does_not_declare()
    {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();
        let read = concat!(
            r#"{"born":"5:0:r_aaaaaaaaaaaa","#,
            r#""f":{"shine":["gold","4:0:r_aaaaaaaaaaaa"],"stage":["draft","5:0:r_aaaaaaaaaaaa"],"#,
            r#""title":[{"a":"x","b":[1,10]},"5:0:r_aaaaaaaaaaaa"],"zest":[1,"4:0:r_aaaaaaaaaaaa"]},"#,
            r#""life":["alive","5:0:r_aaaaaaaaaaaa"],"v":{"number":7},"#,
            r#""x":{"notes":{"merged":true,"rev":3,"text":"First \"draft\""},"été":{"merged":true}}}"#,
        );
        // A part of which nothing is declared stands beside one of as many that are.
        let undeclared_register = r#"{"f":{"shine":["gold","4:0:r_aaaaaaaaaaaa"]},"x":{"notes":{"merged":false,"rev":1,"text":""}}}"#;
        let undeclared_text = r#"{"v":{"number":7},"x":{"memo":{"merged":true}}}"#;
        let undeclared_serial =
            r#"{"v":{"speed":7},"x":{"notes":{"merged":false,"rev":1,"text":""}}}"#;
        let records = [
            read,
            undeclared_register,
            undeclared_text,
            undeclared_serial,
        ];

        let encoded = records.map(|record| {
            let record = Json::parse(record.as_bytes()).unwrap();
            Record::decode(task, &record).unwrap().encode()
        });

        assert_eq!(encoded.each_ref().map(Canonical::as_str), records);
    }

    #[test]
    fn a_record_is_visible_as_a_singleton_while_alive_while_a_visible_when_field_holds_a_value_or_while_it_holds_any()
     {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let probe = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let mini = task_registry();
        let records = [
            (probe.type_decl("meta"), r#"{}"#),
            (
                probe.type_decl("card"),
                r#"{"life":["alive","5:0:r_aaaaaaaaaaaa"]}"#,
            ),
            (
                probe.type_decl("card"),
                r#"{"life":["dead","5:0:r_aaaaaaaaaaaa"]}"#,
            ),
            (
                probe.type_decl("card"),
                r#"{"f":{"title":["Big task","5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                probe.type_decl("mark"),
                r#"{"f":{"done":[null,"5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                probe.type_decl("mark"),
                r#"{"f":{"done":[false,"5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                probe.type_decl("mark"),
                r#"{"f":{"opens":["b_00000001","5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                probe.type_decl("mark"),
                r#"{"x":{"memo":{"merged":false,"rev":1,"text":" \u00a0\n"}}}"#,
            ),
            (
                probe.type_decl("mark"),
                r#"{"x":{"memo":{"merged":false,"rev":1,"text":" Big task "}}}"#,
            ),
            (mini.type_decl("pin"), r#"{}"#),
            (
                mini.type_decl("pin"),
                r#"{"f":{"done":[null,"5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                mini.type_decl("label"),
                r#"{"f":{"name":["","5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                mini.type_decl("label"),
                r#"{"f":{"name":["Big task","5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                mini.type_decl("pin"),
                r#"{"f":{"shine":[null,"5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
            (
                mini.type_decl("pin"),
                r#"{"x":{"memo":{"merged":false,"rev":1,"text":""}}}"#,
            ),
            (mini.type_decl("pin"), r#"{"v":{"number":7}}"#),
            (
                probe.type_decl("mark"),
                r#"{"f":{"shine":["gold","5:0:r_aaaaaaaaaaaa"]}}"#,
            ),
        ];

        let visible = records.map(|(declared, record)| {
            let record = Json::parse(record.as_bytes()).unwrap();
            Record::decode(declared.unwrap(), &record).unwrap().is_visible()
        });

        assert_eq!(
            visible,
            [
                true, true, false, false, false, true, false, false, true, false, true, false,
                true, true, true, false, false
            ]
        );
    }

    #[test]
    fn a_record_refuses_what_its_type_cannot_hold_naming_where() {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();
        let pin = registry.type_decl("pin").unwrap();
        let records = [
            (task, r#"{"z":1}"#),
            (task, r#"{"f":{}}"#),
            (task, r#"{"life":"alive"}"#),
            (task, r#"{"life":["gone","5:0:r_aaaaaaaaaaaa"]}"#),
            (task, r#"{"born":5}"#),
            (task, r#"{"born":"5:0"}"#),
            (task, r#"{"f":{"title":"Big task"}}"#),
            (task, r#"{"f":{"stage":["started","5:0:r_aaaaaaaaaaaa"]}}"#),
            (task, r#"{"x":{"title":["Big task","5:0:r_aaaaaaaaaaaa"]}}"#),
            (task, r#"{"x":{"notes":{"text":"First draft","rev":3}}}"#),
            (
                task,
                r#"{"x":{"notes":{"text":"First draft","rev":3,"merged":false,"foo":1}}}"#,
            ),
            (
                task,
                r#"{"x":{"notes":{"text":"First draft","rev":-1,"merged":false}}}"#,
            ),
            (task, r#"{"x":{"notes":{"text":7,"rev":3,"merged":false}}}"#),
            (task, r#"{"v":{"number":0}}"#),
            (pin, r#"{"life":["alive","5:0:r_aaaaaaaaaaaa"]}"#),
            (pin, r#"{"born":"5:0:r_aaaaaaaaaaaa"}"#),
        ];

        let refusals: Vec<String> = records
            .iter()
            .map(|(declared, record)| {
                Record::decode(declared, &Json::parse(record.as_bytes()).unwrap())
            })
            .map(|decoded| decoded.unwrap_err().to_string())
            .collect();

        assert_eq!(
            refusals,
            [
                "holds an unknown member",
                "the part f holds no field, where a record leaves an empty part out",
                "life: a string is not a life [state, stamp]",
                "life: the state is a string, neither alive nor dead",
                "born: a number is not a stamp string",
                "born: a stamp lacks the two colons of ms:counter:actor",
                "f.title: a string is not a register [value, stamp]",
                "f.stage: a string is not a ranked value",
                "x.title: a lww field is not carried in x",
                "x.notes: missing member merged",
                "x.notes: holds an unknown member",
                "x.notes.rev: a number is not a seq from 0 to 2^53 - 1",
                "x.notes.text: a number is not a string",
                "v.number: a number is not a serial from 1 to 2^53 - 1",
                "life: the type pin declares no life",
                "born: the type pin has no born identity",
            ]
        );
    }

    #[test]
    fn an_alive_record_names_the_ids_of_its_refs_but_its_parent_and_a_null_and_a_dead_one_names_none()
     {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "list", "scope": "product:p", "identity": "keyed", "idPattern": "^l[0-9]$",
                     "life": true, "deadRows": "keep", "origins": ["replica"], "fields": {}},
                    {"type": "task", "scope": "product:p", "identity": "keyed", "idPattern": "^t[0-9]$",
                     "life": true, "deadRows": "keep", "origins": ["replica"],
                     "fields": {
                        "listId": {"kind": "const", "writer": "client", "ref": "list", "parent": true},
                        "movedTo": {"kind": "lww", "writer": "client", "ref": "list"},
                        "blockedBy": {"kind": "lww", "writer": "client", "ref": "task",
                                      "domain": {"type": "string", "nullable": true}},
                        "title": {"kind": "lww", "writer": "client"}
                     }}
                ]
            }"#,
        )
        .unwrap();
        let registry = Registry::load(&document).unwrap();
        let task = registry.type_decl("task").unwrap();
        let fields = r#""f":{"blockedBy":[null,"5:0:r_aaaaaaaaaaaa"],"listId":["l1","5:0:r_aaaaaaaaaaaa"],
            "movedTo":["l2","5:0:r_aaaaaaaaaaaa"],"title":["l3","5:0:r_aaaaaaaaaaaa"]}"#;

        let named = ["alive", "dead"].map(|life| {
            let record = format!(r#"{{"life":["{life}","5:0:r_aaaaaaaaaaaa"],{fields}}}"#);
            let record = Record::decode(task, &Json::parse(record.as_bytes()).unwrap()).unwrap();
            let refs = record.refs().into_iter();
            refs.map(|(field, id)| {
                let field = task.field_by_id(field).unwrap().name();
                format!("{field} {}", id.canonical().as_str())
            })
            .collect::<Vec<String>>()
        });

        assert_eq!(named, [vec![r#"movedTo "l2""#.to_string()], vec![]]);
    }

    // Whoever puts a part in place may let its refusal go, so nothing of a refused one is held.
    #[test]
    fn a_record_that_refuses_a_part_holds_what_it_held() {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();
        let pin = registry.type_decl("pin").unwrap();
        let read = |type_decl, record: &str| {
            Record::decode(type_decl, &Json::parse(record.as_bytes()).unwrap()).unwrap()
        };
        let stamp = Stamp::parse("5:0:r_aaaaaaaaaaaa").unwrap();
        let unranked = Register::new(Json::String("Big task".into()), stamp);
        let whole = r#"{"f":{"title":["Big task","5:0:r_aaaaaaaaaaaa"]},"v":{"number":1},"x":{"notes":{"merged":false,"rev":3,"text":"First draft"}}}"#;
        let donor = read(task, whole);

        let title = task.field("title").unwrap();
        let notes = task.field("notes").unwrap();
        let mut held = donor.lattices().clone();
        assert!(held.put_register(task.field("stage").unwrap(), unranked.clone()).is_err());
        assert!(held.put_register(notes, unranked).is_err());
        assert_eq!(&held, donor.lattices());

        let mut record = donor.clone();
        let serial = donor.serial(task.field("number").unwrap()).unwrap();
        assert!(record.put_text(title, donor.text(notes).unwrap().clone()).is_err());
        assert!(record.put_serial(notes, serial).is_err());
        assert_eq!(record, donor);

        let mut lifeless = Lattices::new(pin);
        assert!(lifeless.put_life(Life::new(LifeState::Alive, stamp)).is_err());
        assert!(lifeless.put_born(Born::new(stamp)).is_err());
        assert_eq!(lifeless, Lattices::new(pin));
    }

    #[test]
    fn lattices_hold_registers_of_their_own_types_lattice_fields_in_whichever_load_of_their_registry()
     {
        let registry = task_registry();
        let second_load = task_registry();
        let task = registry.type_decl("task").unwrap();
        let pin = registry.type_decl("pin").unwrap();
        let second_task = second_load.type_decl("task").unwrap();
        let stamp = Stamp::parse("5:0:r_aaaaaaaaaaaa").unwrap();
        let register = Register::new(Json::String("Big task".into()), stamp);

        let title = task.field("title").unwrap();
        let second_title = second_task.field("title").unwrap();
        let held = Lattices::new(task).with_register(second_title, register.clone()).unwrap();
        let lookups = [
            held.register(title),
            held.register(second_title),
            held.register(task.field("stage").unwrap()),
            held.register(pin.field("done").unwrap()),
        ];
        assert_eq!(lookups, [Some(&register), Some(&register), None, None]);

        let fields = [
            pin.field("done").unwrap(),
            task.field("notes").unwrap(),
            task.field("stage").unwrap(),
        ];
        let refusals: Vec<String> = fields
            .iter()
            .map(|field| Lattices::new(task).with_register(field, register.clone()))
            .map(|refused| refused.unwrap_err().to_string())
            .collect();

        assert_eq!(
            refusals,
            [
                "the field done is not the type task's own but another type's",
                "a text field is not carried in f",
                "a string is not a ranked value",
            ]
        );
    }

    #[test]
    fn a_record_opens_its_tree_by_the_opener_of_any_load_of_its_registry_and_stops_under_another_registry()
     {
        let document = include_str!("../../../../api-contract/sync/probe.registry.json");
        let next_version = document.replacen(r#""version": 6"#, r#""version": 7"#, 1);
        let probe = Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap();
        let second_load = Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap();
        let other_registry =
            Registry::load(&Json::parse(next_version.as_bytes()).unwrap()).unwrap();

        let record = |type_name: &str, text: &str| {
            let json = Json::parse(text.as_bytes()).unwrap();
            Record::decode(probe.type_decl(type_name).unwrap(), &json).unwrap()
        };
        let public = record(
            "meta",
            r#"{"f":{"visibility":["public","5:0:r_aaaaaaaaaaaa"]}}"#,
        );
        let private = record(
            "meta",
            r#"{"f":{"visibility":["private","5:0:r_aaaaaaaaaaaa"]}}"#,
        );
        let card = record("card", r#"{"life":["alive","5:0:r_aaaaaaaaaaaa"]}"#);

        let opens = [&public, &private, &card].map(|record| record.opens(&second_load));
        let stopped = panic::catch_unwind(|| card.opens(&other_registry)).unwrap_err();

        let foreign = format!(
            "the field visibility is of the registry {}, and the type card of {}: a product part \
             answered its registry falsely, or its caller holds two registries",
            other_registry.fingerprint(),
            probe.fingerprint()
        );
        assert_eq!(opens, [Some(true), Some(false), None]);
        assert_eq!(stopped.downcast_ref::<String>(), Some(&foreign));
    }

    #[test]
    fn a_field_of_another_registry_is_refused_on_a_write_and_stops_a_read_naming_both_registries() {
        let registry = task_registry();
        let next_version = Json::parse(
            br#"{
                "registry": "mini", "version": 2, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "task", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"],
                     "fields": {"title": {"kind": "lww", "writer": "client"}}}
                ]
            }"#,
        )
        .unwrap();
        let other_registry = Registry::load(&next_version).unwrap();
        let task = registry.type_decl("task").unwrap();
        let other_title = other_registry.type_decl("task").unwrap().field("title").unwrap();

        let stamp = Stamp::parse("5:0:r_aaaaaaaaaaaa").unwrap();
        let register = Register::new(Json::String("Big task".into()), stamp);
        let held = Lattices::new(task)
            .with_register(task.field("title").unwrap(), register.clone())
            .unwrap();

        let written = Lattices::new(task).with_register(other_title, register).unwrap_err();
        let read = panic::catch_unwind(|| held.register(other_title).cloned()).unwrap_err();

        let refused = format!(
            "the field title is of the registry {}, and the type task of {}",
            other_registry.fingerprint(),
            registry.fingerprint()
        );
        let stopped = format!(
            "the field title is of the registry {}, and the type task of {}: a product part \
             answered its registry falsely, or its caller holds two registries",
            other_registry.fingerprint(),
            registry.fingerprint()
        );
        assert_eq!(written.to_string(), refused);
        assert_eq!(read.downcast_ref::<String>(), Some(&stopped));
    }
}
