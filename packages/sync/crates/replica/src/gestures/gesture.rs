use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::fields::{FieldKind, Writer};
use sync_core::declarations::identity::IdentityKind;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{GestureId, ProductName, RecordId, ScopeRef};
use sync_core::json::Json;

use crate::errors::FrameFault;
use crate::model::references::RecordName;

// What a change does to its record. A delete of a keyed record is a put that removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Create,
    Update,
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

    pub fn edited_from(&self) -> Option<&str> {
        self.edited_from.as_deref()
    }
}

// One change of a gesture: a record of the gesture's scope, what is done to it, the values it names, each a client's lattice field of its type, rounded to that field's domain, and the texts it edits, each a client's text field of its type.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    kind: ChangeKind,
    name: RecordName,
    type_decl: Arc<TypeDecl>,
    fields: Vec<(Box<str>, Json)>,
    texts: Vec<(Box<str>, TextEdit)>,
}

impl Change {
    // A change of `scope` from the corpus's form of it. What the argument and the registry alone refuse is refused here, as a fault of the call's shape.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        change: &Json,
    ) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["f", "id", "op", "present", "t", "x"];
        let members = change.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(shape(
            "args.changes",
            "each an op, a type, an id, values, texts and a presence",
        ))?;

        let declared = members.get("t").and_then(Json::as_str);
        let declared = declared.and_then(|type_name| registry.type_decl(type_name));
        let in_scope =
            declared.filter(|declared| Some(declared.scope()) == registry.scope_kind(scope));
        let type_decl = in_scope.ok_or(shape("args.changes.t", "a type its scope holds"))?;

        let id = members.get("id").and_then(|id| RecordId::new(id).ok());
        let id = id.ok_or(shape("args.changes.id", "a record id"))?;

        // An op is one its type takes: a record with a birth is created, updated, deleted and revived, a keyed one with a life is put, and one without a life is written.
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
            fields.push((name.clone(), rounded));
        }

        // A removal carries its life alone, and a put that leaves a record of a whole-put type present names every field a client writes.
        let client_fields = type_decl
            .fields()
            .iter()
            .filter(|field| field.kind().is_lattice() && field.writer() == Writer::Client);
        let names_them_all = client_fields.count() == fields.len();
        let values_fit = match kind {
            ChangeKind::Remove => fields.is_empty(),
            ChangeKind::Put { present: false } => !type_decl.whole_put() || fields.is_empty(),
            ChangeKind::Put { present: true } => !type_decl.whole_put() || names_them_all,
            ChangeKind::Create | ChangeKind::Update | ChangeKind::Revive | ChangeKind::Write => {
                true
            }
        };
        if !values_fit {
            return Err(no_values);
        }

        // A text merges and is no value, so it is edited by a member of its own. A removal carries its life alone and a revive its values: neither edits one.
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
            ChangeKind::Remove | ChangeKind::Revive => texts.is_empty(),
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
            name: RecordName::new(type_decl.name(), id),
            type_decl: Arc::clone(type_decl),
            fields,
            texts,
        })
    }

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

// One gesture as its request said it: the changes of one scope in order, the registers it is held to, the device rows of its product it writes, and how it is grouped and named. It is read by the argument and the registry alone, so what a decision refuses of it is what only the store can tell.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    scope: ScopeRef,
    product: ProductName,
    changes: Vec<Change>,
    guarded: Vec<(RecordName, Box<str>)>,
    device_rows: Vec<(Box<str>, Option<Json>)>,
    atomic: bool,
    hold: bool,
    gesture_id: Option<GestureId>,
}

impl Gesture {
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
        let changes = listed.iter().map(|change| Change::decode(registry, &scope, change));
        let changes = changes.collect::<Result<Vec<Change>, FrameFault>>()?;

        let read = ["atomic", "gestureId", "guard", "hold", "local"];
        let no_opts = shape(
            "args.opts",
            "guards, device rows, whether it is atomic or held, and a gesture id",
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
            guarded,
            device_rows,
            atomic: flag("atomic", "args.opts.atomic")?,
            hold: flag("hold", "args.opts.hold")?,
            gesture_id,
        })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // The product its scope is one of, whose device rows it writes and whose scope holds the record that governs a tree.
    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    // The registers it is held to, each a record's name and a lattice field of its type, in the order they were listed.
    pub fn guarded(&self) -> &[(RecordName, Box<str>)] {
        &self.guarded
    }

    // The device rows it writes, each under its key: a value, or none where the row is deleted.
    pub fn device_rows(&self) -> &[(Box<str>, Option<Json>)] {
        &self.device_rows
    }

    // Every record it names: those it changes and those it guards. A commit reads these and no other record of the scope.
    pub fn names(&self) -> BTreeSet<RecordName> {
        let changed = self.changes.iter().map(|change| &change.name);
        let guarded = self.guarded.iter().map(|(name, _)| name);
        changed.chain(guarded).cloned().collect()
    }

    // Whether it is one intent: an atomic gesture is, and a held one, which is undone whole.
    pub fn is_one_intent(&self) -> bool {
        self.atomic || self.hold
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
            change(r#"{"op":"update","t":"card","id":"card0001","anchor":{"after":null}}"#),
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
            opts(r#"{"retire":["g_first"]}"#),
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

        // Texts that are no object, a lattice field, a text the server writes, an edit that is no text, one that names no text or more than the text it was edited from, texts beside a delete and beside a revive, and a text of a type that is put whole, which declares none.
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
                r#"{"op":"put","t":"fact","id":"2025-01-31","f":{"value":100,"at":1000},"x":{"note":"Big task"}}"#,
            ),
        ];
        assert_eq!(edits, [Some("args.changes.x"); 9]);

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
