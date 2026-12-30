use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_replica::errors::FrameFault;
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::model::notice::ReadNotice;

// What is done to a record. A type takes only some of them, and the registry says which.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    Write,
    Create,
    // Into a list, below another record of it or at the top.
    CreateIn {
        field: &'static str,
        below: Option<RecordId>,
    },
    Update,
    // Below another record of its list, or at the top.
    Move {
        field: &'static str,
        below: Option<RecordId>,
    },
    Revive,
    Delete,
    Put {
        is_present: bool,
    },
}

impl Op {
    fn name(&self) -> &'static str {
        match self {
            Op::Write => "write",
            Op::Create | Op::CreateIn { .. } => "create",
            Op::Update => "update",
            Op::Move { .. } => "move",
            Op::Revive => "revive",
            Op::Delete => "delete",
            Op::Put { .. } => "put",
        }
    }
}

// What a product writes to one record. A field it does not name stays as it is.
#[derive(Clone, Debug)]
pub struct RecordWrite {
    op: Op,
    type_name: &'static str,
    id: RecordId,
    values: BTreeMap<Box<str>, Json>,
    texts: BTreeMap<Box<str>, Json>,
}

impl RecordWrite {
    // Of a record that is never made or deleted, only written.
    pub fn new(type_name: &'static str, id: &str) -> RecordWrite {
        RecordWrite::with_op(Op::Write, type_name, RecordId::named(id))
    }

    pub fn create(type_name: &'static str, id: RecordId) -> RecordWrite {
        RecordWrite::with_op(Op::Create, type_name, id)
    }

    // Into its list, whose order stands in `field`, below another record or at the top.
    pub fn create_in(
        type_name: &'static str,
        id: RecordId,
        field: &'static str,
        below: Option<RecordId>,
    ) -> RecordWrite {
        RecordWrite::with_op(Op::CreateIn { field, below }, type_name, id)
    }

    pub fn update(type_name: &'static str, id: RecordId) -> RecordWrite {
        RecordWrite::with_op(Op::Update, type_name, id)
    }

    // Drops it in its list, whose order stands in `field`, below another record or at the top.
    pub fn place(
        type_name: &'static str,
        id: RecordId,
        field: &'static str,
        below: Option<RecordId>,
    ) -> RecordWrite {
        RecordWrite::with_op(Op::Move { field, below }, type_name, id)
    }

    pub fn revive(type_name: &'static str, id: RecordId) -> RecordWrite {
        RecordWrite::with_op(Op::Revive, type_name, id)
    }

    pub fn delete(type_name: &'static str, id: RecordId) -> RecordWrite {
        RecordWrite::with_op(Op::Delete, type_name, id)
    }

    // Of a record that its id alone makes, there or not.
    pub fn put(type_name: &'static str, id: RecordId, is_present: bool) -> RecordWrite {
        RecordWrite::with_op(Op::Put { is_present }, type_name, id)
    }

    fn with_op(op: Op, type_name: &'static str, id: RecordId) -> RecordWrite {
        RecordWrite {
            op,
            type_name,
            id,
            values: BTreeMap::new(),
            texts: BTreeMap::new(),
        }
    }

    pub fn with_value(mut self, field: &str, value: Json) -> RecordWrite {
        self.values.insert(field.into(), value);
        self
    }

    // A text goes with the one it was typed over, so what was written elsewhere since is joined to it.
    pub fn with_text(mut self, field: &str, text: &str, typed_over: &str) -> RecordWrite {
        let edit = ObjectBuilder::new().str("text", text).str("from", typed_over);
        self.texts.insert(field.into(), edit.object());
        self
    }

    // Whether it changes nothing: a write or an update of no field. Every other op says something by itself.
    pub fn is_empty(&self) -> bool {
        match self.op {
            Op::Write | Op::Update => self.values.is_empty() && self.texts.is_empty(),
            Op::Create
            | Op::CreateIn { .. }
            | Op::Move { .. }
            | Op::Revive
            | Op::Delete
            | Op::Put { .. } => false,
        }
    }

    // As its record is measured to be sent, which leaves out what is done to it.
    pub fn measured_bytes(&self) -> usize {
        let record = ObjectBuilder::new().str("t", self.type_name).json("id", self.id.to_json());

        Canonical::new(&self.with_fields(record).object()).as_str().len()
    }

    fn with_fields(&self, mut record: ObjectBuilder) -> ObjectBuilder {
        if !self.values.is_empty() {
            record = record.json("f", Json::Object(Object::new(self.values.clone())));
        }
        if !self.texts.is_empty() {
            record = record.json("x", Json::Object(Object::new(self.texts.clone())));
        }
        record
    }

    fn into_change(self) -> Json {
        let mut change = ObjectBuilder::new()
            .str("op", self.op.name())
            .str("t", self.type_name)
            .json("id", self.id.to_json());

        match &self.op {
            Op::CreateIn { field, below } | Op::Move { field, below } => {
                let below = below.as_ref().map_or(Json::Null, RecordId::to_json);
                let anchor = ObjectBuilder::new().str("field", field).json("below", below);
                change = change.json("anchor", anchor.object());
            }
            Op::Put { is_present } => change = change.bool("present", *is_present),
            Op::Write | Op::Create | Op::Update | Op::Revive | Op::Delete => {}
        }

        self.with_fields(change).object()
    }
}

// What one act writes, all of it or nothing.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    changes: Vec<Json>,
    // Each once and in order, by its record's type, its id and its field.
    guards: BTreeSet<(Box<str>, RecordId, Box<str>)>,
    retired: Vec<Json>,
    device_rows: BTreeMap<Box<str>, Json>,
    superseded: Vec<GestureId>,
    let_go: Vec<ReadNotice>,
    is_held: bool,
    command: Option<Json>,
    predicted: Vec<Json>,
}

impl Draft {
    pub fn new() -> Draft {
        Draft::default()
    }

    // Whether it writes nothing, neither records nor rows of the phone's, and lets go of nothing.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
            && self.retired.is_empty()
            && self.device_rows.is_empty()
            && self.let_go.is_empty()
            && self.command.is_none()
    }

    pub fn with(mut self, write: RecordWrite) -> Draft {
        if !write.is_empty() {
            self.changes.push(write.into_change());
        }
        self
    }

    // Asks the account to do what its own rules decide.
    pub fn calling(self, name: &str, args: Json) -> Draft {
        let command = ObjectBuilder::new().str("name", name).json("args", args);

        Draft {
            command: Some(command.object()),
            ..self
        }
    }

    // What a command is expected to leave of a record, which is shown until the account has answered.
    pub fn predicting(mut self, predicted: RecordWrite) -> Draft {
        self.predicted.push(predicted.into_change());
        self
    }

    // The act fails where one of these fields has moved by the time the account takes it.
    pub fn guarding(mut self, type_name: &str, id: &RecordId, fields: &[&str]) -> Draft {
        let guards = fields.iter().map(|field| (type_name.into(), id.clone(), Box::from(*field)));
        self.guards.extend(guards);
        self
    }

    // Ends what is queued of a record, which the act leaves nothing to write to.
    pub fn retiring(mut self, type_name: &str, id: &RecordId) -> Draft {
        let retired = ObjectBuilder::new().str("t", type_name).json("id", id.to_json());
        self.retired.push(retired.object());
        self
    }

    // A row of the product's that stays on this phone, or its end.
    pub fn with_device_row(mut self, key: &str, value: Option<Json>) -> Draft {
        self.device_rows.insert(key.into(), value.unwrap_or(Json::Null));
        self
    }

    // It waits on the phone until its Undo is gone.
    pub fn held(self) -> Draft {
        Draft {
            is_held: true,
            ..self
        }
    }

    // Takes the place of what earlier acts wrote and nobody was sent.
    pub fn superseding(mut self, gestures: &[GestureId]) -> Draft {
        self.superseded.extend_from_slice(gestures);
        self
    }

    // Tells no more of what the account refused, in the same write: the draft carries it on, or a person gave it up. An act with an Undo cannot.
    pub fn letting_go(mut self, refusals: &[ReadNotice]) -> Draft {
        self.let_go.extend_from_slice(refusals);
        self
    }

    // As a row of the phone's keeps it until its turn comes. Only a draft of changes alone waits so, one that is held for its Undo among them.
    pub fn into_row(self) -> Result<Json, FrameFault> {
        let is_changes_alone = self.guards.is_empty()
            && self.superseded.is_empty()
            && self.let_go.is_empty()
            && self.device_rows.is_empty()
            && self.command.is_none();
        if !is_changes_alone {
            return Err(FrameFault::shape("later", "a draft of changes alone"));
        }

        let row = ObjectBuilder::new().json("changes", Json::Array(self.changes.into()));
        let row = row.json("retire", Json::Array(self.retired.into()));
        match self.is_held {
            true => Ok(row.bool("held", true).object()),
            false => Ok(row.object()),
        }
    }

    // None of a row that `into_row` did not make.
    pub fn from_row(row: &Json) -> Option<Draft> {
        let listed = |member: &str| row.get(member).and_then(Json::as_array);

        Some(Draft {
            changes: listed("changes")?.to_vec(),
            retired: listed("retire")?.to_vec(),
            is_held: row.get("held").and_then(Json::as_bool).unwrap_or(false),
            ..Draft::default()
        })
    }

    pub fn gesture(
        self,
        registry: &Registry,
        scope: &ScopeRef,
    ) -> Result<Gesture<SaidChange>, FrameFault> {
        let guards = self.guards.iter().map(|(type_name, id, field)| {
            let guard = ObjectBuilder::new().str("t", type_name).json("id", id.to_json());
            guard.str("field", field).object()
        });
        let superseded = self.superseded.iter();
        let superseded = superseded.map(|gesture| Json::String(gesture.as_str().into())).collect();
        let let_go = self.let_go.iter();
        let let_go = let_go.map(|refusal| refusal.to_json()).collect();
        let opts = ObjectBuilder::new()
            .bool("atomic", self.changes.len() > 1)
            .bool("hold", self.is_held)
            .json("guard", Json::Array(guards.collect()))
            .json("retire", Json::Array(self.retired.into()))
            .json("local", Json::Object(Object::new(self.device_rows)))
            .json("supersede", Json::Array(superseded))
            .json("letGo", Json::Array(let_go));
        let opts = match self.command {
            Some(command) => {
                opts.json("cmd", command).json("predict", Json::Array(self.predicted.into()))
            }
            None => opts,
        };

        let scope = Json::String(scope.to_string().into());
        let changes = Json::Array(self.changes.into());
        Gesture::decode(registry, Some(&scope), Some(&changes), Some(&opts.object()))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::number::Number;

    use super::*;

    fn gesture(scope: &str, changes: &str, opts: &str, registry: &Registry) -> Gesture<SaidChange> {
        let scope = Json::String(scope.into());
        let changes = Json::parse(changes.as_bytes()).unwrap();
        let opts = Json::parse(opts.as_bytes()).unwrap();
        Gesture::decode(registry, Some(&scope), Some(&changes), Some(&opts)).unwrap()
    }

    #[test]
    fn a_draft_becomes_the_gesture_its_corpus_form_does() {
        let registry = include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let scope = ScopeRef::new("tree/t_0123456789abcdef").unwrap();
        let big = RecordId::named("big-task");
        let small = RecordId::named("small-task");
        let edge = Json::Array(Box::new([big.to_json(), small.to_json()]));
        let edge = RecordId::new(&edge).unwrap();

        let label =
            |write: RecordWrite, label: &str| write.with_value("label", Json::String(label.into()));
        let draft = Draft::new()
            .with(label(RecordWrite::create("node", big.clone()), "Big task"))
            .with(label(
                RecordWrite::update("node", small.clone()),
                "Small task",
            ))
            .with(RecordWrite::update("node", big.clone()))
            .with(RecordWrite::place(
                "node",
                small.clone(),
                "ord",
                Some(big.clone()),
            ))
            .with(RecordWrite::revive("node", RecordId::named("old-task")))
            .with(RecordWrite::put("edge", edge.clone(), true))
            .guarding("node", &small, &["ord", "label"])
            .guarding("node", &small, &["ord"])
            .superseding(&[GestureId::new("g1")])
            .letting_go(&[ReadNotice::new("notice:g2/0", 1)]);
        let expected = gesture(
            "tree/t_0123456789abcdef",
            r#"[{"op":"create","t":"node","id":"big-task","f":{"label":"Big task"}},
                {"op":"update","t":"node","id":"small-task","f":{"label":"Small task"}},
                {"op":"move","t":"node","id":"small-task","anchor":{"field":"ord","below":"big-task"}},
                {"op":"revive","t":"node","id":"old-task"},
                {"op":"put","t":"edge","id":["big-task","small-task"],"present":true}]"#,
            r#"{"atomic":true,"supersede":["g1"],"letGo":[{"id":"notice:g2/0","dependents":1}],
                "guard":[{"t":"node","id":"small-task","field":"label"},{"t":"node","id":"small-task","field":"ord"}]}"#,
            &registry,
        );
        assert_eq!(draft.gesture(&registry, &scope), Ok(expected));

        let row = "landing:t_0123456789abcdef";
        let draft = Draft::new()
            .with(RecordWrite::delete("node", big.clone()))
            .retiring("edge", &edge)
            .with_device_row(row, None)
            .held();
        let expected = gesture(
            "tree/t_0123456789abcdef",
            r#"[{"op":"delete","t":"node","id":"big-task"}]"#,
            r#"{"hold":true,"retire":[{"t":"edge","id":["big-task","small-task"]}],"local":{"landing:t_0123456789abcdef":null}}"#,
            &registry,
        );
        assert_eq!(draft.gesture(&registry, &scope), Ok(expected));
    }

    #[test]
    fn a_command_goes_with_what_it_is_expected_to_leave() {
        let registry = include_str!("../../../../api-contract/gym/sync/gym.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let scope = ScopeRef::new("self/gym").unwrap();

        let finished = Json::Number(Number::count(2000));
        let args = ObjectBuilder::new().str("sessionId", "workout1");
        let args = args.json("finishedAt", finished.clone()).object();
        let predicted = RecordWrite::update("session", RecordId::named("workout1"))
            .with_value("finishedAt", finished);
        let draft = Draft::new().calling("gym.finish", args).predicting(predicted);

        let expected = gesture(
            "self/gym",
            "[]",
            r#"{"cmd":{"name":"gym.finish","args":{"sessionId":"workout1","finishedAt":2000}},
                "predict":[{"op":"update","t":"session","id":"workout1","f":{"finishedAt":2000}}]}"#,
            &registry,
        );
        assert_eq!(draft.gesture(&registry, &scope), Ok(expected));
    }

    #[test]
    fn a_draft_of_changes_alone_comes_back_from_the_row_it_waited_in() {
        let registry = include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let scope = ScopeRef::new("tree/t_0123456789abcdef").unwrap();
        let link = [Json::String("big".into()), Json::String("small".into())];
        let link = RecordId::new(&Json::Array(link.into())).unwrap();
        let draft = || {
            Draft::new().with(RecordWrite::put("edge", link.clone(), true)).retiring("edge", &link)
        };

        let kept = Draft::from_row(&draft().into_row().unwrap()).unwrap();
        let written = draft().gesture(&registry, &scope);
        assert_eq!(kept.gesture(&registry, &scope), written);
        let kept = Draft::from_row(&draft().held().into_row().unwrap()).unwrap();
        let written = draft().held().gesture(&registry, &scope);
        assert_eq!(kept.gesture(&registry, &scope), written);

        let called = draft().calling("tree.start", Json::Null);
        assert!(called.into_row().is_err());
        let carrying_on = draft().letting_go(&[ReadNotice::new("notice:g1/0", 0)]);
        assert!(carrying_on.into_row().is_err());
        let giving_up = Draft::new().letting_go(&[ReadNotice::new("notice:g1/0", 0)]);
        assert!(!giving_up.is_empty());
        assert!(Draft::from_row(&Json::Array([].into())).is_none());
    }
}
