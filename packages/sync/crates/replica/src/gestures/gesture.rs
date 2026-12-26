use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::fields::Writer;
use sync_core::declarations::identity::IdentityKind;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{GestureId, RecordId, ScopeRef};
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

// One change of a gesture: a record of the gesture's scope, what is done to it, and the values it names, each a client's lattice field of its type, rounded to that field's domain.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    kind: ChangeKind,
    name: RecordName,
    type_decl: Arc<TypeDecl>,
    fields: Vec<(Box<str>, Json)>,
}

impl Change {
    // A change of `scope` from the corpus's form of it. What the argument and the registry alone refuse is refused here, as a fault of the call's shape.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        change: &Json,
    ) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let read = ["f", "id", "op", "present", "t"];
        let members = change.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(shape(
            "args.changes",
            "each an op, a type, an id, values and a presence",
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

        Ok(Self {
            kind,
            name: RecordName::new(type_decl.name(), id),
            type_decl: Arc::clone(type_decl),
            fields,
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
}

// One gesture as its request said it: the changes of one scope in order, the registers it is held to, and how it is grouped and named. It is read by the argument and the registry alone, so what a decision refuses of it is what only the store can tell.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    scope: ScopeRef,
    changes: Vec<Change>,
    guarded: Vec<(RecordName, Box<str>)>,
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
        let scope = scope.filter(|scope| registry.scope_kind(scope).is_some());
        let scope = scope.ok_or(shape("args.scope", "a scope its registry holds"))?;

        let listed = changes.and_then(Json::as_array);
        let listed = listed.ok_or(shape("args.changes", "a list of changes"))?;
        let changes = listed.iter().map(|change| Change::decode(registry, &scope, change));
        let changes = changes.collect::<Result<Vec<Change>, FrameFault>>()?;

        let read = ["atomic", "gestureId", "guard", "hold"];
        let no_opts = shape(
            "args.opts",
            "guards, whether it is atomic or held, and a gesture id",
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

        let gesture_id = match member("gestureId") {
            Some(id) => {
                let id = id.as_str().ok_or(shape("args.opts.gestureId", "a gesture id"))?;
                Some(GestureId::new(id))
            }
            None => None,
        };

        Ok(Self {
            scope,
            changes,
            guarded,
            atomic: flag("atomic", "args.opts.atomic")?,
            hold: flag("hold", "args.opts.hold")?,
            gesture_id,
        })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    // The registers it is held to, each a record's name and a lattice field of its type, in the order they were listed.
    pub fn guarded(&self) -> &[(RecordName, Box<str>)] {
        &self.guarded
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

        // A text merges and is no value: it is edited by its own member, which this build does not read yet.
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
}
