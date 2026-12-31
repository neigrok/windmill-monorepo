use std::collections::BTreeMap;
use std::sync::Arc;

use crate::declarations::fields::FieldDecl;
use crate::declarations::types::TypeDecl;
use crate::errors::{RecordError, RecordFault};
use crate::json::{CanonicalWalk, Json, Object};
use crate::number::Number;
use crate::record::{Fields, Lattices, ObjectMembers, Part};
use crate::seq::Seq;

// What a write's text was edited from: a head rev of the field, or a text.
#[derive(Clone, Debug, PartialEq)]
pub enum TextBase {
    Rev(Seq),
    Text(Box<str>),
}

impl TextBase {
    const MEMBERS: [&str; 2] = ["rev", "text"];

    pub fn decode(base: &Json) -> Result<Self, RecordError> {
        let members = ObjectMembers::new(base, &Self::MEMBERS)?;
        match (members.get("rev"), members.get("text")) {
            (Some(rev), None) => {
                let Some(rev) = Seq::parse(rev) else {
                    return Err(RecordError::new("rev", RecordFault::NotASeq(rev.kind())));
                };
                Ok(Self::Rev(rev))
            }
            (None, Some(text)) => {
                let Some(text) = text.as_str() else {
                    return Err(RecordError::new(
                        "text",
                        RecordFault::NotAString(text.kind()),
                    ));
                };
                Ok(Self::Text(text.into()))
            }
            (Some(_), Some(_)) => Err(RecordError::new("", RecordFault::BothBases)),
            (None, None) => Err(RecordError::new(
                "",
                RecordFault::MissingMember("rev or text"),
            )),
        }
    }

    // The base that `to_json` says, in a canonical text.
    fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        text.sign(b'{')?;
        let base = if text.member("rev").is_some() {
            Self::Rev(Seq::new(text.count()?)?)
        } else {
            text.member("text")?;
            Self::Text(text.text()?)
        };
        text.sign(b'}')?;

        Some(base)
    }

    pub fn to_json(&self) -> Json {
        let member = match self {
            Self::Rev(rev) => (Box::from("rev"), Json::Number(Number::count(rev.get()))),
            Self::Text(text) => (Box::from("text"), Json::String(text.clone())),
        };
        Json::Object(Object::new(BTreeMap::from([member])))
    }
}

// A text delta `{text, base}`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextWrite {
    text: Box<str>,
    base: TextBase,
}

impl TextWrite {
    const MEMBERS: [&str; 2] = ["base", "text"];

    pub fn new(text: &str, base: TextBase) -> Self {
        Self {
            text: text.into(),
            base,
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

        let base = members.required("base")?;
        let base = TextBase::decode(base).map_err(|error| error.within("base"))?;

        Ok(Self::new(text, base))
    }

    // The write that `to_json` says, in a canonical text.
    pub fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        text.sign(b'{')?;
        text.member("base")?;
        let base = TextBase::read(text)?;
        text.member("text")?;
        let whole = text.text()?;
        text.sign(b'}')?;

        Some(Self { text: whole, base })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn base(&self) -> &TextBase {
        &self.base
    }

    pub fn to_json(&self) -> Json {
        let members = BTreeMap::from([
            (Box::from("text"), Json::String(self.text.clone())),
            (Box::from("base"), self.base.to_json()),
        ]);
        Json::Object(Object::new(members))
    }
}

// A partial record of one declaration: what joins, and its text writes. Its id is the caller's.
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    lattices: Lattices,
    texts: Fields<TextWrite>,
}

impl Delta {
    const MEMBERS: [&str; 6] = ["t", "id", "life", "born", "f", "x"];

    // A delta of what joins alone, its declaration the lattices'.
    pub fn new(lattices: Lattices) -> Self {
        Self {
            lattices,
            texts: Fields::new(),
        }
    }

    pub fn decode(type_decl: &Arc<TypeDecl>, delta: &Json) -> Result<Self, RecordError> {
        let members = ObjectMembers::new(delta, &Self::MEMBERS)?;
        for part in [Part::Registers, Part::Texts] {
            let values = part.members(members.object())?;
            if values.iter().any(|(name, _)| type_decl.field(name).is_none()) {
                let fault = RecordFault::UndeclaredField {
                    type_name: type_decl.name().into(),
                };
                return Err(RecordError::new(part.name(), fault));
            }
        }

        let lattices = Lattices::decode(type_decl, &members)?;

        let written = Part::Texts.members(members.object())?;
        let mut texts = Fields::with_room(written.len());
        for (name, write) in written {
            let Some(field) = type_decl.field(name) else {
                continue;
            };

            let write = Part::Texts.check(field).and_then(|()| TextWrite::decode(write));
            let write = write.map_err(|error| error.within(&format!("x.{name}")))?;
            texts.insert(field.id(), write);
        }

        Ok(Self { lattices, texts })
    }

    // A text write of one of the delta's own text fields.
    pub fn put_text(&mut self, field: &FieldDecl, write: TextWrite) -> Result<(), RecordError> {
        self.type_decl().check_own(field)?;
        Part::Texts.check(field)?;

        self.texts.insert(field.id(), write);
        Ok(())
    }

    pub fn with_text(mut self, field: &FieldDecl, write: TextWrite) -> Result<Self, RecordError> {
        self.put_text(field, write)?;
        Ok(self)
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        self.lattices.type_decl()
    }

    pub fn lattices(&self) -> &Lattices {
        &self.lattices
    }

    pub fn text(&self, field: &FieldDecl) -> Option<&TextWrite> {
        self.texts.get(self.type_decl(), field)
    }

    pub fn texts(&self) -> impl Iterator<Item = (&FieldDecl, &TextWrite)> {
        self.texts.iter(self.type_decl())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarations::registry::Registry;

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
                        "notes": {"kind": "text", "writer": "client", "unit": "bytes", "max": 100}
                     }}
                ]
            }"#,
        )
        .unwrap();

        Registry::load(&document).unwrap()
    }

    #[test]
    fn a_delta_carries_text_writes_and_refuses_fields_its_type_does_not_declare() {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();
        let notes = task.field("notes").unwrap();
        let delta = br#"{"t":"task","id":"abcdefgh","x":{"notes":{"text":"Second draft","base":{"rev":3}}}}"#;
        let refused = [
            r#"{"f":{"shine":["gold","5:0:r_aaaaaaaaaaaa"]}}"#,
            r#"{"v":{"title":1}}"#,
            r#"{"x":{"notes":{"text":"Second draft","base":{"rev":3},"foo":1}}}"#,
            r#"{"x":{"notes":{"text":"Second draft","base":{"rev":3,"text":"First draft"}}}}"#,
            r#"{"x":{"notes":{"text":"Second draft","base":{}}}}"#,
            r#"{"x":{"notes":{"text":"Second draft","base":{"rev":-1}}}}"#,
        ];

        let decoded = Delta::decode(task, &Json::parse(delta).unwrap()).unwrap();
        let refusals: Vec<String> = refused
            .iter()
            .map(|delta| Delta::decode(task, &Json::parse(delta.as_bytes()).unwrap()))
            .map(|decoded| decoded.unwrap_err().to_string())
            .collect();

        let based_on_rev = TextWrite::new("Second draft", TextBase::Rev(Seq::new(3).unwrap()));
        assert_eq!(decoded.text(notes), Some(&based_on_rev));
        assert_eq!(
            refusals,
            [
                "f: holds a field the type task does not declare",
                "holds an unknown member",
                "x.notes: holds an unknown member",
                "x.notes.base: a base is {rev} or {text}, and this one holds both",
                "x.notes.base: missing member rev or text",
                "x.notes.base.rev: a number is not a seq from 0 to 2^53 - 1",
            ]
        );
    }

    #[test]
    fn a_delta_that_refuses_a_text_holds_what_it_held() {
        let registry = task_registry();
        let task = registry.type_decl("task").unwrap();
        let written =
            Json::parse(br#"{"x":{"notes":{"base":{"rev":1},"text":"First draft"}}}"#).unwrap();
        let mut held = Delta::decode(task, &written).unwrap();
        let before = held.clone();
        let write = held.text(task.field("notes").unwrap()).unwrap().clone();

        let refused = held.put_text(task.field("title").unwrap(), write).unwrap_err();

        assert_eq!(refused.to_string(), "a lww field is not carried in x");
        assert_eq!(held, before);
    }
}
