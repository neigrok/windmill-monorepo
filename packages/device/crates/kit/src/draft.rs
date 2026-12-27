use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::errors::FrameFault;
use sync_replica::gestures::gesture::{Gesture, SaidChange};

// What a product writes to one record that is never made or deleted, only written. A field it does not name stays as it is.
#[derive(Debug)]
pub struct RecordWrite {
    type_name: &'static str,
    id: Box<str>,
    values: ObjectBuilder,
    texts: ObjectBuilder,
}

impl RecordWrite {
    pub fn new(type_name: &'static str, id: &str) -> RecordWrite {
        RecordWrite {
            type_name,
            id: id.into(),
            values: ObjectBuilder::new(),
            texts: ObjectBuilder::new(),
        }
    }

    pub fn with_value(self, field: &str, value: Json) -> RecordWrite {
        RecordWrite {
            values: self.values.json(field, value),
            ..self
        }
    }

    // A text goes with the one it was typed over, so what was written elsewhere since is joined to it.
    pub fn with_text(self, field: &str, text: &str, typed_over: &str) -> RecordWrite {
        let edit = ObjectBuilder::new().str("text", text).str("from", typed_over);
        RecordWrite {
            texts: self.texts.json(field, edit.object()),
            ..self
        }
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.texts.is_empty()
    }

    fn into_change(self) -> Json {
        let mut change =
            ObjectBuilder::new().str("op", "write").str("t", self.type_name).str("id", &self.id);

        if !self.values.is_empty() {
            change = change.json("f", self.values.object());
        }
        if !self.texts.is_empty() {
            change = change.json("x", self.texts.object());
        }

        change.object()
    }
}

// What one act writes, all of it or nothing.
#[derive(Debug, Default)]
pub struct Draft {
    changes: Vec<Json>,
    superseded: Vec<GestureId>,
}

impl Draft {
    pub fn new() -> Draft {
        Draft::default()
    }

    pub fn with(mut self, write: RecordWrite) -> Draft {
        if !write.is_empty() {
            self.changes.push(write.into_change());
        }
        self
    }

    // Takes the place of what earlier acts wrote and nobody was sent.
    pub fn superseding(mut self, gestures: &[GestureId]) -> Draft {
        self.superseded.extend_from_slice(gestures);
        self
    }

    pub fn gesture(
        self,
        registry: &Registry,
        scope: &ScopeRef,
    ) -> Result<Gesture<SaidChange>, FrameFault> {
        let superseded = self.superseded.iter();
        let superseded = superseded.map(|gesture| Json::String(gesture.as_str().into())).collect();
        let opts = ObjectBuilder::new()
            .bool("atomic", self.changes.len() > 1)
            .json("supersede", Json::Array(superseded));

        let scope = Json::String(scope.to_string().into());
        let changes = Json::Array(self.changes.into());
        Gesture::decode(registry, Some(&scope), Some(&changes), Some(&opts.object()))
    }
}
