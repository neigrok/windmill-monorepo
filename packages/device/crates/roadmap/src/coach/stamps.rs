use std::collections::BTreeMap;

use product_roadmap::ids::{StepId, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::drawn::{DrawnRecord, RoadmapScope};

// The name of a record among all that a turn has stamps of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StampedRecord(Box<str>);

impl StampedRecord {
    pub fn new(scope: RoadmapScope, type_name: &str, id: &Json) -> StampedRecord {
        let id = Canonical::new(id);

        StampedRecord(format!("{} {type_name} {}", scope.name(), id.as_str()).into())
    }
}

// When each part of one record was last written, by the stamps of its life and of every field it holds.
#[derive(Clone, PartialEq)]
pub struct RecordStamps {
    scope: RoadmapScope,
    type_name: Box<str>,
    id: Json,
    life: Option<Box<str>>,
    fields: BTreeMap<Box<str>, Box<str>>,
}

impl RecordStamps {
    pub const LIFE: &'static str = "life";

    pub fn new(scope: RoadmapScope, type_name: &str, id: Json) -> RecordStamps {
        RecordStamps {
            scope,
            type_name: type_name.into(),
            id,
            life: None,
            fields: BTreeMap::new(),
        }
    }

    pub fn from_drawn(scope: RoadmapScope, drawn: &DrawnRecord<'_>) -> RecordStamps {
        let lattices = drawn.record().lattices();
        let life = lattices.life().map(|life| life.stamp()).filter(|stamp| !stamp.is_unset());
        let written = lattices.registers().map(|(field, register)| (field, register.stamp()));

        let stamps = RecordStamps::new(scope, drawn.type_name(), drawn.record_id().to_json());
        let stamps = stamps.with_life(life.map(|stamp| stamp.to_string()).as_deref());
        written.filter(|(_, stamp)| !stamp.is_unset()).fold(stamps, |stamps, (field, stamp)| {
            stamps.with_field(field.name(), &stamp.to_string())
        })
    }

    pub fn with_life(self, life: Option<&str>) -> RecordStamps {
        RecordStamps {
            life: life.map(Box::from),
            ..self
        }
    }

    pub fn with_field(mut self, field: &str, stamp: &str) -> RecordStamps {
        self.fields.insert(field.into(), stamp.into());
        self
    }

    pub fn life(&self) -> Option<&str> {
        self.life.as_deref()
    }

    pub fn field(&self, field: &str) -> Option<&str> {
        self.fields.get(field).map(|stamp| &**stamp)
    }

    // The record itself, by which a later reading of it is told from any other's.
    pub fn record(&self) -> StampedRecord {
        StampedRecord::new(self.scope, &self.type_name, &self.id)
    }

    // Of one part of it, its life among them by that name.
    pub fn register(&self, register: &str) -> Option<&str> {
        match register {
            RecordStamps::LIFE => self.life(),
            field => self.field(field),
        }
    }

    pub fn is_of(&self, type_name: &str, id: &str) -> bool {
        &*self.type_name == type_name && self.id.as_str() == Some(id)
    }

    // Whether a read that answered this step answered what the record says: the step itself, its mark, or a link into it.
    pub fn tells_of_step(&self, tree: TreeId, step: &StepId) -> bool {
        let is_step = |id: Option<&Json>| id.and_then(Json::as_str) == Some(step.as_str());

        match (self.scope, &*self.type_name) {
            (RoadmapScope::Overlay(of), DrawnRecord::MARK)
            | (RoadmapScope::Tree(of), DrawnRecord::STEP) => of == tree && is_step(Some(&self.id)),
            (RoadmapScope::Tree(of), DrawnRecord::EDGE) => {
                of == tree && is_step(self.id.as_array().and_then(<[Json]>::last))
            }
            (RoadmapScope::Account | RoadmapScope::Tree(_) | RoadmapScope::Overlay(_), _) => false,
        }
    }

    pub fn tells_of_kind(&self, tree: TreeId) -> bool {
        self.scope == RoadmapScope::Tree(tree) && &*self.type_name == DrawnRecord::KIND
    }

    pub fn json(&self) -> Json {
        let fields = self.fields.iter();
        let fields = fields.fold(ObjectBuilder::new(), |fields, (field, stamp)| {
            fields.str(field, stamp)
        });

        ObjectBuilder::new()
            .str("scope", &self.scope.name())
            .str("t", &self.type_name)
            .json("id", self.id.clone())
            .str_or_null("life", self.life())
            .json("f", fields.object())
            .object()
    }
}
