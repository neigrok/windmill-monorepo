use std::collections::BTreeMap;

use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::intent::{KindRegister, MarkRegister, StepRegister};
use product_roadmap::records::EdgeKey;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Stamp;

use crate::coach::stamps::{RecordStamps, StampedRecord};
use crate::drawn::{DrawnRecord, RoadmapScope};

// One part of a record that a proposal goes by, and when that was written last as the proposal was made. A proposal stands on all of them: once one is written again, it is too old.
#[derive(Clone, PartialEq)]
pub struct BaseRegister {
    type_name: Box<str>,
    id: Json,
    register: Box<str>,
    stamp: Option<Stamp>,
}

impl BaseRegister {
    pub fn new(type_name: &str, id: Json, register: &str) -> BaseRegister {
        BaseRegister {
            type_name: type_name.into(),
            id,
            register: register.into(),
            stamp: None,
        }
    }

    pub fn step(step: &StepId, register: StepRegister) -> BaseRegister {
        let register = match register {
            StepRegister::Life => RecordStamps::LIFE,
            StepRegister::Label => "label",
            StepRegister::Icon => "icon",
            StepRegister::Color => "color",
            StepRegister::Ord => "ord",
            StepRegister::Status => "status",
            StepRegister::Description => "description",
            StepRegister::Links => "links",
            StepRegister::Branch => "branch",
        };

        let id = Json::String(step.as_str().into());
        BaseRegister::new(DrawnRecord::STEP, id, register)
    }

    pub fn link(link: &EdgeKey) -> BaseRegister {
        let ends = [link.from(), link.to()].map(|end| Json::String(end.as_str().into()));
        let id = Json::Array(ends.into());

        BaseRegister::new(DrawnRecord::EDGE, id, RecordStamps::LIFE)
    }

    pub fn kind(kind: &KindId, register: KindRegister) -> BaseRegister {
        let register = match register {
            KindRegister::Life => RecordStamps::LIFE,
            KindRegister::Hue => "hue",
            KindRegister::Label => "label",
            KindRegister::Description => "description",
            KindRegister::Ord => "ord",
        };

        let id = Json::String(kind.as_str().into());
        BaseRegister::new(DrawnRecord::KIND, id, register)
    }

    pub fn mark(step: &StepId, register: MarkRegister) -> BaseRegister {
        let register = match register {
            MarkRegister::Mark => "mark",
        };

        let id = Json::String(step.as_str().into());
        BaseRegister::new(DrawnRecord::MARK, id, register)
    }

    // None of what a record keeps that names no part of one, or whose stamp cannot be read.
    pub fn from_json(kept: &Json) -> Option<BaseRegister> {
        let text = |name: &str| kept.get(name).and_then(Json::as_str);
        let register = BaseRegister::new(text("t")?, kept.get("id")?.clone(), text("register")?);
        let stamp = text("stamp").map(Stamp::parse).transpose().ok()?;

        Some(register.with_stamp(stamp))
    }

    pub fn with_stamp(self, stamp: Option<Stamp>) -> BaseRegister {
        BaseRegister { stamp, ..self }
    }

    // The same of a new record, under the id it is to have.
    pub fn with_minted(self, ids: &BTreeMap<String, String>) -> BaseRegister {
        match self.id.as_str().and_then(|id| ids.get(id)) {
            Some(id) => BaseRegister {
                id: Json::String(id.as_str().into()),
                ..self
            },
            None => self,
        }
    }

    // The part's name, as the record's stamps have it.
    pub fn name(&self) -> &str {
        &self.register
    }

    pub fn is_life(&self) -> bool {
        &*self.register == RecordStamps::LIFE
    }

    // The steps or the kind it is of: a link's two, the one it leads to last.
    pub fn owners(&self) -> Vec<&str> {
        match self.id.as_array() {
            Some(ends) => ends.iter().filter_map(Json::as_str).collect(),
            None => self.id.as_str().into_iter().collect(),
        }
    }

    pub fn record(&self, tree: TreeId) -> StampedRecord {
        let scope = match &*self.type_name {
            DrawnRecord::MARK => RoadmapScope::Overlay(tree),
            _ => RoadmapScope::Tree(tree),
        };

        StampedRecord::new(scope, &self.type_name, &self.id)
    }

    pub fn json(&self) -> Json {
        let stamp = self.stamp.map(|stamp| stamp.to_string());

        ObjectBuilder::new()
            .str("t", &self.type_name)
            .json("id", self.id.clone())
            .str("register", &self.register)
            .str_or_null("stamp", stamp.as_deref())
            .object()
    }
}

// When each part of a roadmap was last written, by the record it is of.
pub struct StampBook<'s> {
    tree: TreeId,
    records: BTreeMap<StampedRecord, &'s RecordStamps>,
}

impl<'s> StampBook<'s> {
    // Of one record that stands more than once, the last holds.
    pub fn new(tree: TreeId, stamps: &'s [RecordStamps]) -> StampBook<'s> {
        StampBook {
            tree,
            records: stamps.iter().map(|stamps| (stamps.record(), stamps)).collect(),
        }
    }

    pub fn stamp(&self, register: &BaseRegister) -> Option<Stamp> {
        let record = self.records.get(&register.record(self.tree))?;

        record.register(&register.register)
    }

    // Whether any of what a proposal stands on was written since, or cannot be told.
    pub fn has_moved(&self, base: &[Json]) -> bool {
        base.iter().any(|kept| match BaseRegister::from_json(kept) {
            Some(register) => self.stamp(&register) != register.stamp,
            None => true,
        })
    }
}
