use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::fields::{FieldKind, Writer};
use sync_core::declarations::identity::{Identity, IdentityKind};
use sync_core::declarations::leaves::LeafBase;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::delta::{TextBase, TextWrite};
use sync_core::id::{DerivedStem, GestureId, MintRecipe, ProductName, RecordId, ScopeRef};
use sync_core::json::Json;
use sync_core::order_key::OrderKey;
use sync_core::record::Text;

use crate::errors::FrameFault;
use crate::gestures::command::{Command, Prediction, Projection};
use crate::model::notice::ReadNotice;
use crate::model::references::RecordName;

// What a change does to its record. A delete of a keyed record is a put that removes it, and a move is dropped at its anchor and writes the one field that places it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Create,
    Update,
    Move,
    Remove,
    Revive,
    Put { present: bool },
    Write,
}

// A text as a change edits it: what it becomes, and the text it was edited from where its product says so. One that says nothing was edited from the text that is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    text: Box<str>,
    edited_from: Option<Box<str>>,
}

impl TextEdit {
    // An edit from the corpus's form of it: the new text alone, or `{text, from}`, and no member more.
    pub fn decode(edit: &Json) -> Option<Self> {
        match edit {
            Json::String(text) => Some(Self {
                text: text.clone(),
                edited_from: None,
            }),
            Json::Object(members) if members.holds_only(&["from", "text"]) => {
                let text = members.get("text")?.as_str()?;
                let edited_from = match members.get("from") {
                    Some(from) => Some(from.as_str()?),
                    None => None,
                };

                Some(Self {
                    text: text.into(),
                    edited_from: edited_from.map(Box::from),
                })
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    // What it writes over the text that is shown: none where that is the text already. One edited from the confirmed head's text is based on that head's rev, and any other on the text it was edited from, which is the one shown where it says none.
    pub fn write(&self, shown: &str, head: Option<&Text>) -> Option<TextWrite> {
        if &*self.text == shown {
            return None;
        }

        let from = self.edited_from.as_deref().unwrap_or(shown);
        let base = match head.filter(|head| head.text() == from) {
            Some(head) => TextBase::Rev(head.rev()),
            None => TextBase::Text(from.into()),
        };
        Some(TextWrite::new(&self.text, base))
    }
}

// How a change names its record as its request says it: by the id it gives, or, a create that gives none, by the stem its type derives ids from the label it gives, or by its type's mint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaidId {
    Given(RecordId),
    Derived(DerivedStem),
    Minted(MintRecipe),
}

// Where a create or a move is dropped: an order field of its type, and the record it is dropped below, or none for the top of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    field: Box<str>,
    below: Option<RecordId>,
}

impl Anchor {
    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn below(&self) -> Option<&RecordId> {
        self.below.as_ref()
    }
}

// One change as its request said it, before its scope is asked anything: what is done, to a record of which type, the values it names and the texts it edits, as a change has them, and what a change does not: a create may leave its id to its type, and a create or a move its place to an anchor.
#[derive(Clone, Debug, PartialEq)]
pub struct SaidChange {
    kind: ChangeKind,
    type_decl: Arc<TypeDecl>,
    id: SaidId,
    fields: Vec<(Box<str>, Json)>,
    texts: Vec<(Box<str>, TextEdit)>,
    anchor: Option<Anchor>,
}

impl SaidChange {
    // A change of `scope` from the corpus's form of it. What the argument and the registry alone refuse is refused here, as a fault of the call's shape.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        change: &Json,
    ) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["anchor", "f", "id", "label", "op", "present", "t", "x"];
        let members = change.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(shape(
            "args.changes",
            "each an op, a type, an id or a label, values, texts, a presence and an anchor",
        ))?;

        let declared = members.get("t").and_then(Json::as_str);
        let declared = declared.and_then(|type_name| registry.type_decl(type_name));
        let in_scope =
            declared.filter(|declared| Some(declared.scope()) == registry.scope_kind(scope));
        let type_decl = in_scope.ok_or(shape("args.changes.t", "a type its scope holds"))?;

        // An op is one its type takes: a record with a birth is created, updated, moved, deleted and revived, a keyed one with a life is put, and one without a life is written.
        let identity = type_decl.identity().kind();
        let born = matches!(identity, IdentityKind::Minted | IdentityKind::Derived);
        let keyed_with_life = identity == IdentityKind::Keyed && type_decl.life();
        let present = match members.get("present") {
            Some(present) => {
                Some(present.as_bool().ok_or(shape("args.changes.present", "true or false"))?)
            }
            None => None,
        };
        let kind = match (members.get("op").and_then(Json::as_str), present) {
            (Some("create"), None) if born => ChangeKind::Create,
            (Some("update"), None) if born => ChangeKind::Update,
            (Some("move"), None) if born => ChangeKind::Move,
            (Some("delete"), None) if born => ChangeKind::Remove,
            (Some("revive"), None) if born => ChangeKind::Revive,
            (Some("delete"), None) if keyed_with_life => ChangeKind::Put { present: false },
            (Some("put"), present) if keyed_with_life => ChangeKind::Put {
                present: present.unwrap_or(true),
            },
            (Some("write"), None) if !type_decl.life() => ChangeKind::Write,
            (Some(_) | None, Some(_) | None) => {
                return Err(shape("args.changes.op", "an op its type takes"));
            }
        };

        // A change names its record by its id. A create alone may give none: its type derives one from the label it gives in its place, or mints one. A label beside an id, or of a type that derives none, would be passed over, so it is at fault.
        let no_id = shape(
            "args.changes.id",
            "a record id, which a create alone may leave out",
        );
        let no_label = shape(
            "args.changes.label",
            "a label its type derives an id from, on a create that gives no id",
        );
        let given_id = match members.get("id") {
            Some(id) => Some(RecordId::new(id).map_err(|_| no_id.clone())?),
            None => None,
        };
        let label = match members.get("label") {
            Some(label) => Some(label.as_str().ok_or(no_label.clone())?),
            None => None,
        };
        let creates = kind == ChangeKind::Create;
        let id = match (given_id, label) {
            (Some(id), None) => SaidId::Given(id),
            (Some(_), Some(_)) => return Err(no_label),
            (None, Some(_)) if !creates => return Err(no_label),
            (None, None) if !creates => return Err(no_id),
            (None, Some(label)) => match type_decl.identity() {
                Identity::Derived { rule, .. } => {
                    let stem = DerivedStem::new(rule, label).map_err(|_| no_label.clone())?;
                    SaidId::Derived(stem)
                }
                Identity::Minted { .. } => return Err(no_label),
                Identity::Keyed { .. } | Identity::Singleton { .. } => {
                    unreachable!("a create is of a type whose records are born")
                }
            },
            (None, None) => match type_decl.identity() {
                Identity::Minted { mint, .. } | Identity::Derived { mint, .. } => {
                    SaidId::Minted(mint.clone())
                }
                Identity::Keyed { .. } | Identity::Singleton { .. } => {
                    unreachable!("a create is of a type whose records are born")
                }
            },
        };

        let no_values = shape(
            "args.changes.f",
            "the values its op takes, each of a client's lattice field of its type",
        );
        let given = match members.get("f") {
            Some(values) => values.as_object().ok_or(no_values.clone())?.members(),
            None => &[],
        };
        let mut fields = Vec::new();
        for (name, value) in given {
            let written_by_a_client = type_decl
                .field(name)
                .filter(|field| field.kind().is_lattice() && field.writer() == Writer::Client);
            let field = written_by_a_client.ok_or(no_values.clone())?;

            let rounded =
                field.domain().map_or_else(|| value.clone(), |domain| domain.rounded(value));
            let leaves =
                registry.check_leaves(type_decl.leaves(), LeafBase::Field(field.id()), &rounded);
            leaves.map_err(|_| no_values.clone())?;
            fields.push((name.clone(), rounded));
        }

        // An anchor drops a create or a move into a list: an order field of its type that a client writes, below a record or at the top. A move carries one, and no other op takes one.
        let no_anchor = shape(
            "args.changes.anchor",
            "on a create or a move, an order field of its type and the record it is dropped below, or null",
        );
        let anchor = match members.get("anchor") {
            Some(anchor) => {
                let said = anchor.as_object().filter(|said| said.holds_only(&["below", "field"]));
                let said = said.ok_or(no_anchor.clone())?;

                let field = said.get("field").and_then(Json::as_str);
                let field = field.and_then(|field| type_decl.field(field)).filter(|field| {
                    let is_lattice = field.kind().is_lattice();
                    field.orders_records() && is_lattice && field.writer() == Writer::Client
                });
                let field = field.ok_or(no_anchor.clone())?;
                let below = said.get("below").ok_or(no_anchor.clone())?;
                let below = match below {
                    Json::Null => None,
                    Json::Bool(_)
                    | Json::Number(_)
                    | Json::String(_)
                    | Json::Array(_)
                    | Json::Object(_) => Some(RecordId::new(below).map_err(|_| no_anchor.clone())?),
                };

                Some(Anchor {
                    field: field.name().into(),
                    below,
                })
            }
            None => None,
        };
        let anchor_fits = match kind {
            ChangeKind::Create => true,
            ChangeKind::Move => anchor.is_some(),
            ChangeKind::Update
            | ChangeKind::Remove
            | ChangeKind::Revive
            | ChangeKind::Put { .. }
            | ChangeKind::Write => anchor.is_none(),
        };
        if !anchor_fits {
            return Err(no_anchor);
        }

        // A removal carries its life alone and a move its anchor, a put that leaves a record of a whole-put type present names every field a client writes, and no change names a value for the field its anchor places.
        let client_fields = type_decl
            .fields()
            .iter()
            .filter(|field| field.kind().is_lattice() && field.writer() == Writer::Client);
        let names_them_all = client_fields.count() == fields.len();
        let values_fit = match kind {
            ChangeKind::Remove | ChangeKind::Move => fields.is_empty(),
            ChangeKind::Put { present: false } => !type_decl.whole_put() || fields.is_empty(),
            ChangeKind::Put { present: true } => !type_decl.whole_put() || names_them_all,
            ChangeKind::Create | ChangeKind::Update | ChangeKind::Revive | ChangeKind::Write => {
                true
            }
        };
        let placed_field = anchor.as_ref().map(|anchor| &*anchor.field);
        let placed_twice = fields.iter().any(|(name, _)| Some(&**name) == placed_field);
        if !values_fit || placed_twice {
            return Err(no_values);
        }

        // A text merges and is no value, so it is edited by a member of its own. A removal carries its life alone, a move its anchor and a revive its values: none of them edits one.
        let no_texts = shape(
            "args.changes.x",
            "the texts its op edits, each a client's text field of its type",
        );
        let edited = match members.get("x") {
            Some(texts) => texts.as_object().ok_or(no_texts.clone())?.members(),
            None => &[],
        };
        let mut texts = Vec::new();
        for (name, edit) in edited {
            let written_by_a_client = type_decl.field(name).filter(|field| {
                matches!(field.kind(), FieldKind::Text) && field.writer() == Writer::Client
            });
            let field = written_by_a_client.ok_or(no_texts.clone())?;

            let edit = TextEdit::decode(edit).ok_or(no_texts.clone())?;
            texts.push((Box::from(field.name()), edit));
        }
        let edits_fit = match kind {
            ChangeKind::Remove | ChangeKind::Revive | ChangeKind::Move => texts.is_empty(),
            ChangeKind::Create
            | ChangeKind::Update
            | ChangeKind::Put { .. }
            | ChangeKind::Write => true,
        };
        if !edits_fit {
            return Err(no_texts);
        }

        Ok(Self {
            kind,
            type_decl: Arc::clone(type_decl),
            id,
            fields,
            texts,
            anchor,
        })
    }

    pub fn kind(&self) -> ChangeKind {
        self.kind
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub fn id(&self) -> &SaidId {
        &self.id
    }

    pub fn anchor(&self) -> Option<&Anchor> {
        self.anchor.as_ref()
    }

    // The change the diff takes of it: the same under the name its record came to have, with the key it was dropped at as the value of its anchor's field. A key is given for a change that carries an anchor, and for no other.
    pub fn settled(&self, name: RecordName, dropped: Option<OrderKey>) -> Change {
        let placed = self.anchor.iter().zip(dropped);
        let placed =
            placed.map(|(anchor, key)| (anchor.field.clone(), Json::String(key.as_str().into())));

        Change {
            kind: self.kind,
            name,
            type_decl: Arc::clone(&self.type_decl),
            fields: self.fields.iter().cloned().chain(placed).collect(),
            texts: self.texts.clone(),
        }
    }
}

// One change of a gesture as its diff takes it: a record of the gesture's scope by its name, what is done to it, the values it names, each a client's lattice field of its type, rounded to that field's domain, and the texts it edits, each a client's text field of its type. A move names the one value its anchor placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    kind: ChangeKind,
    name: RecordName,
    type_decl: Arc<TypeDecl>,
    fields: Vec<(Box<str>, Json)>,
    texts: Vec<(Box<str>, TextEdit)>,
}

impl Change {
    pub fn kind(&self) -> ChangeKind {
        self.kind
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    // The values it names, each under its field's name.
    pub fn fields(&self) -> &[(Box<str>, Json)] {
        &self.fields
    }

    // The texts it edits, each under its field's name.
    pub fn texts(&self) -> &[(Box<str>, TextEdit)] {
        &self.texts
    }
}

// One gesture: the changes of one scope in order, the command it calls, the registers it is held to, the device rows of its product it writes, what it ends of the queue before it is diffed, and how it is grouped and named. Its request says it as a gesture of said changes, read by the argument and the registry alone, so what a decision refuses of it is what only the store can tell. Once its commit chose each id a create left to it and each place an anchor left to it, it is a gesture of changes, which a diff takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture<C> {
    scope: ScopeRef,
    product: ProductName,
    changes: Vec<C>,
    command: Option<Command>,
    guarded: Vec<(RecordName, Box<str>)>,
    device_rows: Vec<(Box<str>, Option<Json>)>,
    retired: BTreeSet<RecordName>,
    superseded: Vec<GestureId>,
    let_go: Vec<ReadNotice>,
    atomic: bool,
    hold: bool,
    gesture_id: Option<GestureId>,
}

impl Gesture<SaidChange> {
    // A gesture from the arguments of the corpus's `commit` step: its scope, its changes and its opts. No member is passed over: one this build does not read yet is a fault here.
    pub fn decode(
        registry: &Registry,
        scope: Option<&Json>,
        changes: Option<&Json>,
        opts: Option<&Json>,
    ) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let scope = scope.and_then(Json::as_str).and_then(|scope| ScopeRef::new(scope).ok());
        let product = scope.as_ref().and_then(|scope| registry.scope_product(scope));
        let (Some(scope), Some(product)) = (scope, product) else {
            return Err(shape("args.scope", "a scope its registry holds"));
        };

        let listed = changes.and_then(Json::as_array);
        let listed = listed.ok_or(shape("args.changes", "a list of changes"))?;
        let changes = listed.iter().map(|change| SaidChange::decode(registry, &scope, change));
        let changes = changes.collect::<Result<Vec<SaidChange>, FrameFault>>()?;

        // A move and an update of one record are one change, and the field the move places is the move's to write: an update that names it says the field twice. Both name their record by an id they give.
        let mut moved: BTreeSet<(&str, &RecordId, &str)> = BTreeSet::new();
        for change in &changes {
            if let (ChangeKind::Move, SaidId::Given(id), Some(anchor)) =
                (change.kind, &change.id, &change.anchor)
            {
                moved.insert((change.type_decl.name(), id, &anchor.field));
            }
        }
        let said_twice = changes.iter().any(|change| {
            let SaidId::Given(id) = &change.id else {
                return false;
            };
            let type_name = change.type_decl.name();
            let mut named = change.fields.iter();

            change.kind == ChangeKind::Update
                && named.any(|(field, _)| moved.contains(&(type_name, id, &**field)))
        });
        if said_twice {
            return Err(shape(
                "args.changes.f",
                "no value for the field a move of the same record places: that says it twice",
            ));
        }

        let read = [
            "atomic",
            "cmd",
            "gestureId",
            "guard",
            "hold",
            "letGo",
            "local",
            "predict",
            "retire",
            "scopedPredict",
            "supersede",
        ];
        let no_opts = shape(
            "args.opts",
            "a command and what it predicts, guards, device rows, what it ends, the notices it lets go of, whether it is atomic or held, and a gesture id",
        );
        let opts = match opts {
            Some(opts) => {
                let members = opts.as_object().filter(|members| members.holds_only(&read));
                Some(members.ok_or(no_opts)?)
            }
            None => None,
        };
        let member = |name: &str| opts.and_then(|opts| opts.get(name));
        let flag = |name: &str, place: &'static str| match member(name) {
            Some(flag) => flag.as_bool().ok_or(shape(place, "true or false")),
            None => Ok(false),
        };

        let command = Command::decode(
            registry,
            &scope,
            member("cmd"),
            member("predict"),
            member("scopedPredict"),
        )?;

        // A guard names one register of a record of the scope, whoever writes it. One listed twice guards once, where it was listed first.
        let no_guard = shape(
            "args.opts.guard",
            "each a type its scope holds, an id and a lattice field",
        );
        let listed = match member("guard") {
            Some(guards) => guards.as_array().ok_or(no_guard.clone())?,
            None => &[],
        };
        // Each register is guarded once, in the order the gesture lists them. The ones met are a set, so a long list is not read once for each of its guards.
        let mut guarded: Vec<(RecordName, Box<str>)> = Vec::new();
        let mut met = BTreeSet::new();
        for guard in listed {
            let members =
                guard.as_object().filter(|members| members.holds_only(&["field", "id", "t"]));
            let members = members.ok_or(no_guard.clone())?;

            let declared = members.get("t").and_then(Json::as_str);
            let declared = declared.and_then(|type_name| registry.type_decl(type_name));
            let in_scope =
                declared.filter(|declared| Some(declared.scope()) == registry.scope_kind(&scope));
            let type_decl = in_scope.ok_or(no_guard.clone())?;
            let id = members.get("id").and_then(|id| RecordId::new(id).ok());
            let field = members.get("field").and_then(Json::as_str);
            let field = field.and_then(|field| type_decl.field(field));
            let field = field.filter(|field| field.kind().is_lattice());

            let name = RecordName::new(type_decl.name(), id.ok_or(no_guard.clone())?);
            let register = (name, Box::from(field.ok_or(no_guard.clone())?.name()));
            if met.insert(register.clone()) {
                guarded.push(register);
            }
        }

        // A device row is its product's own, under a key one of that product's rows takes. Null deletes it.
        let no_rows = shape(
            "args.opts.local",
            "device rows, each under a key a row of its product takes",
        );
        let rows = match member("local") {
            Some(rows) => rows.as_object().ok_or(no_rows.clone())?.members(),
            None => &[],
        };
        let mut device_rows = Vec::new();
        for (key, value) in rows {
            product.device_row(key).ok_or(no_rows.clone())?;

            let value = Some(value).filter(|value| **value != Json::Null);
            device_rows.push((key.clone(), value.cloned()));
        }

        // A retire lists records, each by its type and id: one listed twice is listed, and one its scope does not hold names no entry's delta.
        let no_retired = shape("args.opts.retire", "records, each a type and an id");
        let listed = match member("retire") {
            Some(retired) => retired.as_array().ok_or(no_retired.clone())?,
            None => &[],
        };
        let mut retired = BTreeSet::new();
        for record in listed {
            let members = record.as_object().filter(|members| members.holds_only(&["id", "t"]));
            let members = members.ok_or(no_retired.clone())?;

            let type_name = members.get("t").and_then(Json::as_str);
            let id = members.get("id").and_then(|id| RecordId::new(id).ok());
            let (Some(type_name), Some(id)) = (type_name, id) else {
                return Err(no_retired);
            };
            retired.insert(RecordName::new(type_name, id));
        }

        // A supersede lists gestures by their ids, each once: the law has them distinct.
        let no_superseded = shape("args.opts.supersede", "gesture ids, each once");
        let listed = match member("supersede") {
            Some(superseded) => superseded.as_array().ok_or(no_superseded.clone())?,
            None => &[],
        };
        let mut superseded: Vec<GestureId> = Vec::new();
        for gesture in listed {
            let gesture = GestureId::new(gesture.as_str().ok_or(no_superseded.clone())?);
            if superseded.contains(&gesture) {
                return Err(no_superseded);
            }
            superseded.push(gesture);
        }

        // The notices whose content the gesture carries again, as they were read, each once.
        let no_let_go = shape(
            "args.opts.letGo",
            "notices by their ids and how many dependents each was read with, each once",
        );
        let listed = match member("letGo") {
            Some(let_go) => let_go.as_array().ok_or(no_let_go.clone())?,
            None => &[],
        };
        let mut let_go: Vec<ReadNotice> = Vec::new();
        for notice in listed {
            let notice = ReadNotice::decode(notice).ok_or(no_let_go.clone())?;
            if let_go.iter().any(|named| named.id() == notice.id()) {
                return Err(no_let_go);
            }
            let_go.push(notice);
        }

        // An Undo takes a held gesture back whole, and what it carried on would stand nowhere.
        let hold = flag("hold", "args.opts.hold")?;
        if hold && !let_go.is_empty() {
            return Err(shape(
                "args.opts.letGo",
                "none in a gesture an Undo may take back",
            ));
        }

        let gesture_id = match member("gestureId") {
            Some(id) => {
                let id = id.as_str().ok_or(shape("args.opts.gestureId", "a gesture id"))?;
                Some(GestureId::new(id))
            }
            None => None,
        };

        Ok(Self {
            scope,
            product: product.name().clone(),
            changes,
            command,
            guarded,
            device_rows,
            retired,
            superseded,
            let_go,
            atomic: flag("atomic", "args.opts.atomic")?,
            hold,
            gesture_id,
        })
    }

    // The same gesture as a segment of its act: held where the act is, and under the id the act was given, where it was given one.
    pub fn with_hold(self, hold: bool) -> Self {
        Self { hold, ..self }
    }

    pub fn with_gesture_id(self, gesture_id: Option<GestureId>) -> Self {
        Self { gesture_id, ..self }
    }

    // Every record it names: those it changes under an id it gives, those its command predicts in its scope, those it guards, and those it drops a change below. A commit reads these, and of the scope's other records only what an id or a place it is left to choose asks.
    pub fn names(&self) -> BTreeSet<RecordName> {
        let changed = self.changes.iter().filter_map(|change| match &change.id {
            SaidId::Given(id) => Some(RecordName::new(change.type_decl.name(), id.clone())),
            SaidId::Derived(_) | SaidId::Minted(_) => None,
        });
        let dropped_below = self.changes.iter().filter_map(|change| {
            let below = change.anchor.as_ref()?.below.clone()?;
            Some(RecordName::new(change.type_decl.name(), below))
        });
        let predictions = self.command.iter().flat_map(Command::predictions);
        let predicted = predictions.map(Prediction::name).cloned();
        let projections = self.command.iter().filter_map(Command::projections).flatten();
        let own = projections.filter(|projection| *projection.scope() == self.scope);
        let projected = own.flat_map(Projection::names);
        let guarded = self.guarded.iter().map(|(name, _)| name.clone());

        let predicted = predicted.chain(projected);
        changed.chain(dropped_below).chain(predicted).chain(guarded).collect()
    }

    // The gesture a diff takes: each change under the name its record came to have and with the key it was dropped at, one of each for each change, in their order. A change that carries no anchor was dropped at no key.
    pub fn settled(
        &self,
        names: Vec<RecordName>,
        places: Vec<Option<OrderKey>>,
    ) -> Gesture<Change> {
        let settled = self.changes.iter().zip(names).zip(places);
        let changes = settled.map(|((change, name), dropped)| change.settled(name, dropped));

        Gesture {
            scope: self.scope.clone(),
            product: self.product.clone(),
            changes: changes.collect(),
            command: self.command.clone(),
            guarded: self.guarded.clone(),
            device_rows: self.device_rows.clone(),
            retired: self.retired.clone(),
            superseded: self.superseded.clone(),
            let_go: self.let_go.clone(),
            atomic: self.atomic,
            hold: self.hold,
            gesture_id: self.gesture_id.clone(),
        }
    }
}

impl<C> Gesture<C> {
    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // The product its scope is one of, whose device rows it writes and whose scope holds the record that governs a tree.
    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn changes(&self) -> &[C] {
        &self.changes
    }

    // The command it calls, with what that predicts; none of a gesture that only changes records.
    pub fn command(&self) -> Option<&Command> {
        self.command.as_ref()
    }

    // What its command is expected to leave in each other scope than its own.
    pub fn elsewhere(&self) -> Vec<&Projection> {
        let projections = self.command.iter().filter_map(Command::projections).flatten();
        projections.filter(|projection| *projection.scope() != self.scope).collect()
    }

    // The registers it is held to, each a record's name and a lattice field of its type, in the order they were listed.
    pub fn guarded(&self) -> &[(RecordName, Box<str>)] {
        &self.guarded
    }

    // The device rows it writes, each under its key: a value, or none where the row is deleted.
    pub fn device_rows(&self) -> &[(Box<str>, Option<Json>)] {
        &self.device_rows
    }

    // The records whose held removals it retires: a gesture that writes such a record again takes its removal back.
    pub fn retired(&self) -> &BTreeSet<RecordName> {
        &self.retired
    }

    // The gestures it replaces whole, by their ids, in the order it listed them.
    pub fn superseded(&self) -> &[GestureId] {
        &self.superseded
    }

    // The notices it lets go of as it commits, as they were read: what they held then is in the gesture, or the person has had enough of it.
    pub fn let_go(&self) -> &[ReadNotice] {
        &self.let_go
    }

    // Whether it is one intent: an atomic gesture is, a held one, which is undone whole, and one that calls a command.
    pub fn is_one_intent(&self) -> bool {
        self.atomic || self.hold || self.command.is_some()
    }

    pub fn hold(&self) -> bool {
        self.hold
    }

    // The id its product gave it; none where its host mints one.
    pub fn gesture_id(&self) -> Option<&GestureId> {
        self.gesture_id.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::json::Json;

    use super::Gesture;

    // The corpus holds the faults of a value and of a guard. These are the rest: a member the reader cannot read is at fault at its own place, and so is one this build does not read yet, so nothing a product says is passed over.
    #[test]
    fn a_gesture_its_registry_cannot_read_is_at_fault_at_the_member_that_is_wrong() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let faulted = |scope: &str, changes: &str, opts: &str| {
            let scope = Json::String(scope.into());
            let changes = Json::parse(changes.as_bytes()).unwrap();
            let opts = Json::parse(opts.as_bytes()).unwrap();

            let gesture = Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts));
            gesture.err().and_then(|fault| fault.place())
        };
        let renamed = r#"[{"op":"update","t":"card","id":"card0001","f":{"title":"Small task"}}]"#;

        // A scope of another product, and changes that are no list.
        assert_eq!(faulted("self/probe", renamed, "{}"), None);
        assert_eq!(faulted("self/journal", renamed, "{}"), Some("args.scope"));
        assert_eq!(
            faulted("self/probe", r#"{"op":"update"}"#, "{}"),
            Some("args.changes")
        );

        // A change: a member this build does not read, a type of another scope, an id that is none, an op its type does not take, a presence no put says, values that are no object, and values beside a delete, which carries its life alone.
        let change = |change: &str| faulted("self/probe", &format!("[{change}]"), "{}");
        let changes = [
            change(r#"{"op":"update","t":"card","id":"card0001","stamp":"1000:0:r_aaaaaaaaaaaa"}"#),
            change(r#"{"op":"update","t":"tag","id":"urgent"}"#),
            change(r#"{"op":"update","t":"card","id":7}"#),
            change(r#"{"op":"put","t":"card","id":"card0001"}"#),
            change(r#"{"op":"create","t":"day","id":"2025-01-31"}"#),
            change(r#"{"op":"write","t":"day","id":"2025-01-31"}"#),
            change(r#"{"op":"delete","t":"day","id":"2025-01-31","present":false}"#),
            change(r#"{"op":"put","t":"day","id":"2025-01-31","present":"no"}"#),
            change(r#"{"op":"update","t":"card","id":"card0001","f":["Small task"]}"#),
            change(r#"{"op":"delete","t":"card","id":"card0001","f":{"title":"Small task"}}"#),
        ];
        assert_eq!(
            changes,
            [
                Some("args.changes"),
                Some("args.changes.t"),
                Some("args.changes.id"),
                Some("args.changes.op"),
                Some("args.changes.op"),
                Some("args.changes.op"),
                Some("args.changes.op"),
                Some("args.changes.present"),
                Some("args.changes.f"),
                Some("args.changes.f"),
            ]
        );

        // A text merges and is no value: it is edited by its own member, and among the values it is at fault.
        let memo = r#"[{"op":"write","t":"mark","id":"urgent","f":{"memo":"Small task"}}]"#;
        assert_eq!(
            faulted("self/overlay/b_00000001", memo, "{}"),
            Some("args.changes.f")
        );

        // Its opts: a member this build does not read, a flag that is none, an id that is no string, and guards that are no list or say more than a register's name.
        let opts = |opts: &str| faulted("self/probe", renamed, opts);
        let opted = [
            opts(r#"{"capture":"probe.capture"}"#),
            opts(r#"{"atomic":1}"#),
            opts(r#"{"hold":"yes"}"#),
            opts(r#"{"gestureId":7}"#),
            opts(r#"{"guard":{"t":"card","id":"card0001","field":"title"}}"#),
            opts(
                r#"{"guard":[{"t":"card","id":"card0001","field":"title","stamp":"1000:0:r_aaaaaaaaaaaa"}]}"#,
            ),
        ];
        assert_eq!(
            opted,
            [
                Some("args.opts"),
                Some("args.opts.atomic"),
                Some("args.opts.hold"),
                Some("args.opts.gestureId"),
                Some("args.opts.guard"),
                Some("args.opts.guard"),
            ]
        );

        // The command it calls: one that says more than a name and arguments, a prediction of no command, and predictions that are no list, that change what is no record of the scope, or that number what is no serial.
        let calls = [
            opts(r#"{"cmd":{"name":"probe.end","args":{},"scope":"self/probe"}}"#),
            opts(r#"{"predict":[]}"#),
            opts(r#"{"cmd":{"name":"probe.end","args":{}},"predict":{}}"#),
            opts(
                r#"{"cmd":{"name":"probe.end","args":{}},"predict":[{"op":"update","t":"tag","id":"elm"}]}"#,
            ),
            opts(r#"{"cmd":{"name":"probe.end","args":{}},"predict":[{"op":"update","t":"run"}]}"#),
            opts(
                r#"{"cmd":{"name":"probe.end","args":{}},"predict":[{"op":"update","t":"run","id":"run00001","v":{"endedAt":1}}]}"#,
            ),
        ];
        assert_eq!(
            calls,
            [
                Some("args.opts.cmd"),
                Some("args.opts.predict"),
                Some("args.opts.predict"),
                Some("args.opts.predict.t"),
                Some("args.opts.predict.id"),
                Some("args.opts.predict.v"),
            ]
        );

        // What it calls may write in several scopes: predictions there of no command, or of one that writes in its own alone, some of each kind, a scope the registry does not hold or without its predictions, a type the command declares none of, and a record predicted twice in one scope that two lists name.
        let branch = |opted: &str| {
            let cmd = r#"{"name":"probe.branch","args":{}}"#;
            opts(&format!(r#"{{"cmd":{cmd},{opted}}}"#))
        };
        let created = r#"{"op":"create","t":"board","id":"b_00000002"}"#;
        let scoped = [
            opts(r#"{"scopedPredict":[]}"#),
            opts(r#"{"cmd":{"name":"probe.end","args":{}},"scopedPredict":[]}"#),
            branch(&format!(
                r#""predict":[{created}],"scopedPredict":[{{"scope":"self/probe","changes":[]}}]"#
            )),
            branch(r#""scopedPredict":{}"#),
            branch(r#""scopedPredict":[{"scope":"tree/oak","changes":[]}]"#),
            branch(r#""scopedPredict":[{"scope":"tree/b_00000001"}]"#),
            branch(
                r#""scopedPredict":[{"scope":"self/probe","changes":[{"op":"create","t":"card","id":"card0002"}]}]"#,
            ),
            branch(&format!(
                r#""scopedPredict":[{{"scope":"self/probe","changes":[{created}]}},{{"scope":"self/probe","changes":[{created}]}}]"#
            )),
            branch(&format!(r#""predict":[{created}],"scopedPredict":[]"#)),
        ];
        assert_eq!(
            scoped,
            [
                Some("args.opts.scopedPredict"),
                Some("args.opts.scopedPredict"),
                Some("args.opts.scopedPredict"),
                Some("args.opts.scopedPredict"),
                Some("args.opts.scopedPredict"),
                Some("args.opts.scopedPredict"),
                Some("args.opts.scopedPredict.t"),
                Some("args.opts.scopedPredict.id"),
                None,
            ]
        );

        // What it ends: a retire that is no list, that names a gesture, or that says more of a record than its type and id, and a supersede that is no list, that names a record, or that names a gesture twice.
        let ends = [
            opts(r#"{"retire":{"t":"card","id":"card0001"}}"#),
            opts(r#"{"retire":["g_first"]}"#),
            opts(r#"{"retire":[{"t":"card","id":"card0001","field":"title"}]}"#),
            opts(r#"{"supersede":"g_first"}"#),
            opts(r#"{"supersede":[{"t":"card","id":"card0001"}]}"#),
            opts(r#"{"supersede":["g_first","g_second","g_first"]}"#),
        ];
        assert_eq!(
            ends,
            [
                Some("args.opts.retire"),
                Some("args.opts.retire"),
                Some("args.opts.retire"),
                Some("args.opts.supersede"),
                Some("args.opts.supersede"),
                Some("args.opts.supersede"),
            ]
        );

        // A record listed twice is listed, a record of a type its scope does not hold names nothing, and neither is at fault.
        let listed = r#"{"retire":[{"t":"card","id":"card0001"},{"t":"card","id":"card0001"},{"t":"tag","id":"elm"}],"supersede":["g_first","g_second"]}"#;
        assert_eq!(opts(listed), None);
    }

    // The corpus holds an anchor that neither view holds, a value beside an anchor and an update beside a move of its record. These are the rest of what a change may say wrong of the id or the place it leaves to its scope.
    #[test]
    fn an_id_or_a_place_left_to_the_scope_is_at_fault_where_the_op_or_the_type_takes_none() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let faulted = |scope: &str, change: &str| {
            let scope = Json::String(scope.into());
            let changes = Json::parse(format!("[{change}]").as_bytes()).unwrap();
            let opts = Json::parse(b"{}").unwrap();

            let gesture = Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts));
            gesture.err().and_then(|fault| fault.place())
        };
        let card = |change: &str| faulted("self/probe", change);
        let tag = |change: &str| faulted("tree/b_00000001", change);

        // A create may leave its id to its type's mint, or to a label where its type derives ids, and its place to an anchor, as a move does.
        let read = [
            card(r#"{"op":"create","t":"card","f":{"title":"Big task"}}"#),
            card(r#"{"op":"create","t":"card","anchor":{"field":"ord","below":null}}"#),
            card(
                r#"{"op":"move","t":"card","id":"card0001","anchor":{"field":"ord","below":"card0002"}}"#,
            ),
            tag(r#"{"op":"create","t":"tag","label":"Big task"}"#),
            tag(r#"{"op":"create","t":"tag"}"#),
        ];
        assert_eq!(read, [None; 5]);

        // No op but a create leaves its id out. A label is at fault on a type that derives none, beside an id, on an op that creates nothing, and where it is no text.
        let ids = [
            card(r#"{"op":"update","t":"card","f":{"title":"Big task"}}"#),
            card(r#"{"op":"put","t":"day","f":{"score":100}}"#),
            card(r#"{"op":"create","t":"card","label":"Big task"}"#),
            tag(r#"{"op":"create","t":"tag","id":"urgent","label":"Big task"}"#),
            tag(r#"{"op":"update","t":"tag","label":"Big task"}"#),
            tag(r#"{"op":"create","t":"tag","label":7}"#),
        ];
        assert_eq!(
            ids,
            [
                Some("args.changes.id"),
                Some("args.changes.id"),
                Some("args.changes.label"),
                Some("args.changes.label"),
                Some("args.changes.label"),
                Some("args.changes.label"),
            ]
        );

        // An anchor on an op that is dropped nowhere, a move without one, a field that orders no list, an anchor that says more or less than a field and what it is below, one below what is no id, and one that is no object.
        let anchors = [
            card(
                r#"{"op":"update","t":"card","id":"card0001","anchor":{"field":"ord","below":null}}"#,
            ),
            card(
                r#"{"op":"delete","t":"card","id":"card0001","anchor":{"field":"ord","below":null}}"#,
            ),
            card(r#"{"op":"move","t":"card","id":"card0001"}"#),
            card(r#"{"op":"create","t":"card","anchor":{"field":"title","below":null}}"#),
            card(r#"{"op":"create","t":"card","anchor":{"field":"ord"}}"#),
            card(
                r#"{"op":"create","t":"card","anchor":{"field":"ord","below":null,"above":null}}"#,
            ),
            card(r#"{"op":"create","t":"card","anchor":{"field":"ord","below":7}}"#),
            card(r#"{"op":"create","t":"card","anchor":"ord"}"#),
        ];
        assert_eq!(anchors, [Some("args.changes.anchor"); 8]);

        // A move carries its anchor alone: a value beside it is at fault. So is a text, where a card holds one, in the test below.
        let moved =
            r#"{"op":"move","t":"card","id":"card0001","anchor":{"field":"ord","below":null}"#;
        assert_eq!(
            card(&format!(r#"{moved},"f":{{"title":"Big task"}}}}"#)),
            Some("args.changes.f")
        );
    }

    // The probe declares a text on a record without a life alone, and no text its server writes. Here a card holds notes a client writes and a log the server writes, so every op meets a text.
    #[test]
    fn a_text_is_edited_under_its_own_member_and_a_device_row_under_a_key_its_product_takes() {
        let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let body = r#""body": { "kind": "lww""#;
        let texts = concat!(
            r#""notes": { "kind": "text", "writer": "client", "unit": "bytes", "max": 40 }, "#,
            r#""log": { "kind": "text", "writer": "server", "unit": "bytes", "max": 40 }, "#,
        );
        let with_texts = probe.replacen(body, &format!("{texts}{body}"), 1);
        let registry = Registry::load(&Json::parse(with_texts.as_bytes()).unwrap()).unwrap();
        let faulted = |scope: &str, changes: &str, opts: &str| {
            let scope = Json::String(scope.into());
            let changes = Json::parse(changes.as_bytes()).unwrap();
            let opts = Json::parse(opts.as_bytes()).unwrap();

            let gesture = Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts));
            gesture.err().and_then(|fault| fault.place())
        };

        // A text is edited by an op that may write: the new text alone, or with the text it was edited from. A delete beside no text is read.
        let change = |change: &str| faulted("self/probe", &format!("[{change}]"), "{}");
        let read = [
            change(r#"{"op":"create","t":"card","id":"card0001","x":{"notes":"Big task"}}"#),
            change(
                r#"{"op":"update","t":"card","id":"card0001","x":{"notes":{"text":"Big task","from":"Small task"}}}"#,
            ),
            change(
                r#"{"op":"update","t":"card","id":"card0001","x":{"notes":{"text":"Big task"}}}"#,
            ),
            change(r#"{"op":"delete","t":"card","id":"card0001","x":{}}"#),
        ];
        assert_eq!(read, [None, None, None, None]);

        // Texts that are no object, a lattice field, a text the server writes, an edit that is no text, one that names no text or more than the text it was edited from, texts beside a delete, beside a revive and beside a move, and a text of a type that is put whole, which declares none.
        let edits = [
            change(r#"{"op":"update","t":"card","id":"card0001","x":["Big task"]}"#),
            change(r#"{"op":"update","t":"card","id":"card0001","x":{"title":"Big task"}}"#),
            change(r#"{"op":"update","t":"card","id":"card0001","x":{"log":"Big task"}}"#),
            change(r#"{"op":"update","t":"card","id":"card0001","x":{"notes":7}}"#),
            change(
                r#"{"op":"update","t":"card","id":"card0001","x":{"notes":{"from":"Small task"}}}"#,
            ),
            change(
                r#"{"op":"update","t":"card","id":"card0001","x":{"notes":{"text":"Big task","base":{"rev":1}}}}"#,
            ),
            change(r#"{"op":"delete","t":"card","id":"card0001","x":{"notes":"Big task"}}"#),
            change(r#"{"op":"revive","t":"card","id":"card0001","x":{"notes":"Big task"}}"#),
            change(
                r#"{"op":"move","t":"card","id":"card0001","anchor":{"field":"ord","below":null},"x":{"notes":"Big task"}}"#,
            ),
            change(
                r#"{"op":"put","t":"fact","id":"2025-01-31","f":{"value":100,"at":1000},"x":{"note":"Big task"}}"#,
            ),
        ];
        assert_eq!(edits, [Some("args.changes.x"); 10]);

        // A device row is its product's, in a tree's scope and in an overlay's too. Null deletes it.
        let rows = |scope: &str, opts: &str| faulted(scope, "[]", opts);
        let written = r#"{"local":{"rack":null,"picture:cardAAAA0001":{"width":100}}}"#;
        let scopes = ["self/probe", "tree/b_00000001", "self/overlay/b_00000001"];
        assert_eq!(scopes.map(|scope| rows(scope, written)), [None, None, None]);

        // Rows that are no object, a key no row of the product takes, and one a row's pattern takes only in part.
        let keys = [
            rows("self/probe", r#"{"local":["rack"]}"#),
            rows("self/probe", r#"{"local":{"shelf":100}}"#),
            rows("self/probe", r#"{"local":{"picture:short":100}}"#),
            rows("self/probe", r#"{"local":{"rack ":100}}"#),
        ];
        assert_eq!(keys, [Some("args.opts.local"); 4]);
    }
}
