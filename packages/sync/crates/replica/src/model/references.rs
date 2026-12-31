use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::commands::CommandDecl;
use sync_core::declarations::identity::IdSpace;
use sync_core::declarations::leaves::{Found, Leaf, LeafBase, LeafScope, Role};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::{ScopeKind, TypeDecl};
use sync_core::id::{RecordId, ScopeRef, TreeId};
use sync_core::json::{Json, Object, ObjectBuilder};

// A record as bodies and keys name it: by its type's name and its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordName {
    type_name: Box<str>,
    id: RecordId,
}

impl RecordName {
    pub fn new(type_name: &str, id: RecordId) -> Self {
        Self {
            type_name: type_name.into(),
            id,
        }
    }

    // A name as a call says it, `[type, id]`, as a view's `visible` names a record.
    pub fn decode(name: &Json) -> Option<Self> {
        let [type_name, id] = name.as_array()? else {
            return None;
        };

        Some(Self::new(type_name.as_str()?, RecordId::new(id).ok()?))
    }

    pub fn to_json(&self) -> Json {
        Json::Array(Box::new([
            Json::String(self.type_name.clone()),
            self.id.to_json(),
        ]))
    }

    // The names a call lists, each once: one said twice is no list of names, since nothing a call says is dropped.
    pub fn decode_each_once(names: &Json) -> Option<BTreeSet<Self>> {
        let mut named = BTreeSet::new();
        for name in names.as_array()? {
            if !named.insert(Self::decode(name)?) {
                return None;
            }
        }

        Some(named)
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }
}

// E-8: a record a holder names, with what it is to the holder and the scope it lives in (D-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    role: Role,
    scope: ScopeRef,
    name: RecordName,
}

impl Reference {
    pub fn new(role: Role, scope: ScopeRef, name: RecordName) -> Self {
        Self { role, scope, name }
    }

    // Every record a delta or a guard of `name` touches as `scope` holds it: first its own, which a singleton has though no leaf holds its id and a type nobody declares has alone, then each record its id and its values name, where that one lives.
    pub fn touched(
        registry: &Registry,
        scope: &ScopeRef,
        name: &RecordName,
        holder: &dyn Holder,
    ) -> Vec<Self> {
        let own = Self::new(Role::Identity, scope.clone(), name.clone());
        let Some(declared) = registry.type_decl(name.type_name()) else {
            return vec![own];
        };

        let mut touched = vec![own];
        touched.extend(Traversal::new(registry, declared).referred(scope, holder));
        touched
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn name(&self) -> &RecordName {
        &self.name
    }
}

// One id a map renames: a record by the id it had, the id it takes, and the scope of the command that renamed it. An id a scope owns is renamed in that scope alone, and an id of a global type in every scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    from: RecordName,
    id: RecordId,
    scope: ScopeRef,
}

impl Mapping {
    pub fn new(from: RecordName, id: RecordId, scope: ScopeRef) -> Self {
        Self { from, id, scope }
    }

    pub fn from(&self) -> &RecordName {
        &self.from
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    // The record under the id it takes.
    pub fn name(&self) -> RecordName {
        RecordName::new(self.from.type_name(), self.id.clone())
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }
}

// The logical id map a command's write map makes: an id of a global type is renamed in every scope, and an id a scope owns in that scope alone, so a record's name leads to each scope that renames it.
#[derive(Clone, Debug)]
pub struct RecordMap {
    // The ids a command called again names in place of the ones it was first called with, a creation's too.
    recalled: BTreeMap<RecordName, RecordId>,
    global: BTreeMap<RecordName, RecordId>,
    scoped: BTreeMap<RecordName, Vec<(ScopeRef, RecordId)>>,
    governors: BTreeMap<TreeId, TreeId>,
}

impl RecordMap {
    pub fn new(registry: &Registry, mappings: &[Mapping]) -> Self {
        let is_global = |mapping: &&Mapping| {
            let declared = registry.type_decl(mapping.from.type_name());
            declared.is_some_and(|declared| declared.identity().space() == IdSpace::Global)
        };
        let governor =
            registry.governor().map(|governor| registry.type_decl_by_id(governor).name());

        // A governing record's id is its tree's, so its mapping moves the tree's scopes with it; an id that is no tree's has no scope to move.
        let mut global = BTreeMap::new();
        let mut governors = BTreeMap::new();
        for mapping in mappings.iter().filter(is_global) {
            global.insert(mapping.from.clone(), mapping.id.clone());

            if Some(mapping.from.type_name()) != governor {
                continue;
            }
            let from = mapping.from.id().text().and_then(|text| TreeId::new(&text).ok());
            let id = mapping.id.text().and_then(|text| TreeId::new(&text).ok());
            let (Some(from), Some(id)) = (from, id) else {
                continue;
            };
            governors.insert(from, id);
        }

        // A scope's own mapping is kept under its scope as the governor mappings leave it, whichever of the two names it came by.
        let mut map = Self {
            recalled: BTreeMap::new(),
            global,
            scoped: BTreeMap::new(),
            governors,
        };
        for mapping in mappings.iter().filter(|mapping| !is_global(mapping)) {
            let owner = map.scope(&mapping.scope);
            let renamed_in = map.scoped.entry(mapping.from.clone()).or_default();
            renamed_in.push((owner, mapping.id.clone()));
        }

        map
    }

    // The map for the arguments of one command, which name some records by ids of their own.
    pub fn with_recalled(self, recalled: BTreeMap<RecordName, RecordId>) -> Self {
        Self { recalled, ..self }
    }

    // Whether it moves a governing record, and with it the scopes that record governs.
    pub fn moves_scopes(&self) -> bool {
        !self.governors.is_empty()
    }

    // The id a record of any type takes that a holder in `scope` names there.
    pub fn renamed_id(&self, scope: &ScopeRef, name: &RecordName) -> Option<&RecordId> {
        self.global_id(name).or_else(|| self.scoped_id(&self.scope(scope), name))
    }

    // A record a holder in `scope` is, or guards, as the map renames it: its own id, and the ids of the records a composed one is of.
    pub fn renamed_name(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        name: &RecordName,
    ) -> RecordName {
        let Some(declared) = registry.type_decl(name.type_name()) else {
            return name.clone();
        };

        let record =
            ObjectBuilder::new().str("t", name.type_name()).json("id", name.id().to_json());
        let renamed = Traversal::new(registry, declared).renamed(scope, &record.object(), self);
        match renamed.get("id").and_then(|id| RecordId::new(id).ok()) {
            Some(id) => RecordName::new(name.type_name(), id),
            None => name.clone(),
        }
    }

    // A tree's or an overlay's scope after the governor mappings; any other scope as it is.
    pub fn scope(&self, scope: &ScopeRef) -> ScopeRef {
        match scope {
            ScopeRef::Tree(tree) => {
                ScopeRef::Tree(self.governors.get(tree).unwrap_or(tree).clone())
            }
            ScopeRef::Overlay(tree) => {
                ScopeRef::Overlay(self.governors.get(tree).unwrap_or(tree).clone())
            }
            ScopeRef::Product(_) | ScopeRef::Device(_) => scope.clone(),
        }
    }

    // The id a record of a global type takes, in whichever scope it is named.
    pub fn global_id(&self, name: &RecordName) -> Option<&RecordId> {
        self.global.get(name)
    }

    // The id a record takes in the one scope that owns it, named as the governor mappings leave that scope; the last mapping stands where a map names a record twice, as in the global half.
    pub fn scoped_id(&self, scope: &ScopeRef, name: &RecordName) -> Option<&RecordId> {
        let renamed_in = self.scoped.get(name)?;
        renamed_in.iter().rfind(|(owner, _)| owner == scope).map(|(_, id)| id)
    }
}

// One step of the way from a holder to a value inside it: an object's member or an array's item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Member(Box<str>),
    Item(usize),
}

impl Step {
    // The value the steps lead to, where the holder has one there.
    pub fn find<'a>(steps: &[Step], holder: &'a Json) -> Option<&'a Json> {
        let mut node = holder;
        for step in steps {
            node = match step {
                Self::Member(name) => node.get(name)?,
                Self::Item(index) => node.as_array()?.get(*index)?,
            };
        }

        Some(node)
    }

    // The holder with `value` where the steps lead and everything else as it was; steps that lead nowhere change nothing.
    pub fn written(steps: &[Step], holder: &Json, value: &Json) -> Json {
        let Some((step, rest)) = steps.split_first() else {
            return value.clone();
        };

        match step {
            Self::Member(name) => {
                let Some(object) = holder.as_object() else {
                    return holder.clone();
                };
                let members = object.members().iter().map(|(member, inner)| {
                    if **member != **name {
                        return (member.clone(), inner.clone());
                    }
                    (member.clone(), Self::written(rest, inner, value))
                });
                Json::Object(Object::new(members.collect()))
            }
            Self::Item(index) => {
                let Some(items) = holder.as_array() else {
                    return holder.clone();
                };
                let items = items.iter().enumerate().map(|(at, inner)| {
                    if at != *index {
                        return inner.clone();
                    }
                    Self::written(rest, inner, value)
                });
                Json::Array(items.collect())
            }
        }
    }
}

// What the leaves of a declaration start from, by the names a holder has for it on the wire.
#[derive(Clone, Copy, Debug)]
pub enum Root<'r> {
    Id,
    IdPart(usize),
    Field(&'r str),
    Arguments,
}

impl Root<'_> {
    fn steps(self) -> Vec<Step> {
        match self {
            Self::Id => vec![Step::Member("id".into())],
            Self::IdPart(index) => vec![Step::Member("id".into()), Step::Item(index)],
            Self::Field(name) => vec![
                Step::Member("f".into()),
                Step::Member(name.into()),
                Step::Item(0),
            ],
            Self::Arguments => vec![Step::Member("args".into())],
        }
    }
}

// What a traversal reads: a delta, a row, a guard or a command as the wire carries one, or a delta that was read already.
pub trait Holder {
    // The value there, where the holder has one.
    fn value(&self, root: Root<'_>) -> Option<Cow<'_, Json>>;
}

impl Holder for Json {
    fn value(&self, root: Root<'_>) -> Option<Cow<'_, Json>> {
        Step::find(&root.steps(), self).map(Cow::Borrowed)
    }
}

// E-8's one traversal: the leaves a registry compiled for a record's type or for a command, each with what it starts from.
pub struct Traversal<'r> {
    registry: &'r Registry,
    leaves: Vec<(&'r Leaf, Root<'r>)>,
}

impl<'r> Traversal<'r> {
    // A record's: its id, each part of a tuple id, and each field's value in its register.
    pub fn new(registry: &'r Registry, declared: &'r TypeDecl) -> Self {
        let leaves = declared.leaves().iter().map(|leaf| {
            let root = match leaf.base() {
                LeafBase::Id => Root::Id,
                LeafBase::IdPart(index) => Root::IdPart(index),
                LeafBase::Field(field) => {
                    let Some(field) = declared.field_by_id(field) else {
                        unreachable!("a type's leaf starts from a field of that type");
                    };
                    Root::Field(field.name())
                }
                LeafBase::Arguments => unreachable!("a type's leaf starts from its record"),
            };
            (leaf, root)
        });

        Self {
            registry,
            leaves: leaves.collect(),
        }
    }

    // A command's: every leaf of its declaration starts from its arguments.
    pub fn command(registry: &'r Registry, declared: &'r CommandDecl) -> Self {
        let leaves = declared.leaves().iter().map(|leaf| (leaf, Root::Arguments));

        Self {
            registry,
            leaves: leaves.collect(),
        }
    }

    // D-10: the scope a leaf's record lives in, seen from its holder's. None where a treeFrom source holds no id, and where a holder is read outside the tree its declaration lives in.
    pub fn scope(
        &self,
        leaf: &Leaf,
        holder_scope: &ScopeRef,
        holder: &dyn Holder,
    ) -> Option<ScopeRef> {
        if leaf.role() == Role::Identity {
            return Some(holder_scope.clone());
        }

        let tree = match leaf.scope() {
            LeafScope::Fixed(product) => {
                let product = self.registry.product(*product);
                return Some(ScopeRef::Product(product.name().clone()));
            }
            LeafScope::TreeFrom(path) => {
                let declared = self.leaves.iter();
                let (source, root) = declared
                    .filter(|(other, _)| other.base() == leaf.base())
                    .find(|(other, _)| other.path() == &**path)?;
                let value = holder.value(*root)?;
                let Found::Value(tree) = source.find(&value) else {
                    return None;
                };
                TreeId::new(tree.as_str()?).ok()
            }
            LeafScope::Origin => match holder_scope {
                ScopeRef::Tree(tree) | ScopeRef::Overlay(tree) => Some(tree.clone()),
                // Loading refuses an origin leaf from a product's holder to a tree's type, so a tree's record is asked for here only by a body kept in a scope of another kind than its declaration's.
                ScopeRef::Product(_) | ScopeRef::Device(_) => None,
            },
        };

        match self.registry.type_decl_by_id(leaf.target()).scope() {
            ScopeKind::Product(product) => {
                let product = self.registry.product(product);
                Some(ScopeRef::Product(product.name().clone()))
            }
            ScopeKind::Tree => tree.map(ScopeRef::Tree),
            ScopeKind::Overlay => tree.map(ScopeRef::Overlay),
        }
    }

    // The record a leaf names in a holder of `scope`: none where the holder does not give its id or its scope.
    fn reference(
        &self,
        leaf: &Leaf,
        root: Root<'_>,
        scope: &ScopeRef,
        holder: &dyn Holder,
    ) -> Option<Reference> {
        let value = holder.value(root)?;
        let Found::Value(id) = leaf.find(&value) else {
            return None;
        };

        // A record's own id in whatever shape it takes, a tuple included; any other leaf holds a string.
        let id = match leaf.role() {
            Role::Identity => RecordId::new(id).ok()?,
            Role::Ordinary | Role::Creation => RecordId::named(id.as_str()?),
        };
        let lives_in = self.scope(leaf, scope, holder)?;

        let target = self.registry.type_decl_by_id(leaf.target());
        let name = RecordName::new(target.name(), id);
        Some(Reference::new(leaf.role(), lives_in, name))
    }

    // Each record the holder names in `scope`, with the way to its id, in the leaves' order.
    fn located(&self, scope: &ScopeRef, holder: &Json) -> Vec<(Vec<Step>, Reference)> {
        let located = self.leaves.iter().filter_map(|(leaf, root)| {
            let reference = self.reference(leaf, *root, scope, holder)?;
            let path = leaf.path().iter().map(|name| Step::Member(name.clone()));
            let place: Vec<Step> = root.steps().into_iter().chain(path).collect();
            Some((place, reference))
        });
        located.collect()
    }

    // Each record the holder names in `scope`, in the leaves' order.
    pub fn references(&self, scope: &ScopeRef, holder: &dyn Holder) -> Vec<Reference> {
        let leaves = self.leaves.iter();
        leaves.filter_map(|(leaf, root)| self.reference(leaf, *root, scope, holder)).collect()
    }

    // The same without the holder's own record.
    fn referred(&self, scope: &ScopeRef, holder: &dyn Holder) -> Vec<Reference> {
        let leaves = self.leaves.iter().filter(|(leaf, _)| leaf.role() != Role::Identity);
        leaves.filter_map(|(leaf, root)| self.reference(leaf, *root, scope, holder)).collect()
    }

    // The holder as a map renames it: the ids of global types first, then the ids one scope owns, read again from what the first pass wrote, so that a treeFrom scope follows its renamed tree. A pass reads every leaf before it writes one, so no mapping feeds another; a place two leaves share is written once; no mapping renames a creation, but a command called again names the records it made.
    pub fn renamed(&self, scope: &ScopeRef, holder: &Json, map: &RecordMap) -> Json {
        let mut global = BTreeMap::new();
        for (place, reference) in self.located(scope, holder) {
            let renamed = match reference.role() {
                Role::Creation => None,
                Role::Identity | Role::Ordinary => map.global_id(reference.name()),
            };
            if let Some(id) = map.recalled.get(reference.name()).or(renamed) {
                global.entry(place).or_insert(id.to_json());
            }
        }
        let mut renamed = holder.clone();
        for (place, id) in &global {
            renamed = Step::written(place, &renamed, id);
        }

        let mut scoped = BTreeMap::new();
        for (place, reference) in self.located(&map.scope(scope), &renamed) {
            if reference.role() == Role::Creation || global.contains_key(&place) {
                continue;
            }
            if let Some(id) = map.scoped_id(reference.scope(), reference.name()) {
                scoped.entry(place).or_insert(id.to_json());
            }
        }
        for (place, id) in &scoped {
            renamed = Step::written(place, &renamed, id);
        }

        renamed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_named_where_it_is_held_and_an_overlays_record_in_the_callers_overlay_of_the_tree()
     {
        // The probe names no record of an overlay's type, so adopt's argument and each leaf that names a tag by a board are made to name a mark.
        let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let by_origin = r#""tag": { "type": "ref<mark>" }"#;
        let by_tree_from = r#"{ "path": ["tag"], "type": "mark","#;
        let naming_a_mark = probe
            .replacen(r#""tag": { "type": "ref<tag>" }"#, by_origin, 1)
            .replace(r#"{ "path": ["tag"], "type": "tag","#, by_tree_from);
        let registry = Registry::load(&Json::parse(naming_a_mark.as_bytes()).unwrap()).unwrap();

        let named = |role: Role, scope: &str, type_name: &str, id: &str| {
            let name = RecordName::new(type_name, RecordId::named(id));
            Reference::new(role, ScopeRef::new(scope).unwrap(), name)
        };
        let named_by_command = |command: &str, scope: &str, cmd: &str| {
            let declared = registry.command(registry.command_id(command).unwrap());
            let cmd = Json::parse(cmd.as_bytes()).unwrap();
            Traversal::command(&registry, declared).references(&ScopeRef::new(scope).unwrap(), &cmd)
        };

        let adopted = named_by_command(
            "probe.adopt",
            "tree/b_00000001",
            r#"{"name": "probe.adopt", "args": {"tag": "big", "label": "Big"}}"#,
        );
        let sprouted = named_by_command(
            "probe.sprout",
            "self/probe",
            r#"{"name": "probe.sprout", "args": {"board": "b_00000001", "tag": "big", "child": "b_00000002"}}"#,
        );
        assert_eq!(
            adopted,
            [named(
                Role::Ordinary,
                "self/overlay/b_00000001",
                "mark",
                "big"
            )]
        );
        assert_eq!(
            sprouted,
            [
                named(Role::Ordinary, "self/probe", "board", "b_00000001"),
                named(Role::Ordinary, "self/overlay/b_00000001", "mark", "big"),
                named(Role::Creation, "self/probe", "board", "b_00000002"),
            ]
        );

        // A tree's record a product's scope holds is named there by its own id, and by nothing it refers to.
        let tag = Json::parse(br#"{"t": "tag", "id": "big"}"#).unwrap();
        let declared = registry.type_decl("tag").unwrap();
        let held_by_the_product = Traversal::new(&registry, declared)
            .references(&ScopeRef::new("self/probe").unwrap(), &tag);
        assert_eq!(
            held_by_the_product,
            [named(Role::Identity, "self/probe", "tag", "big")]
        );
    }

    #[test]
    fn a_leaf_that_holds_no_string_names_no_record() {
        let probe = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(probe).unwrap()).unwrap();
        let tree = ScopeRef::new("tree/b_00000001").unwrap();
        let adopted = |tag: &str| {
            let declared = registry.command(registry.command_id("probe.adopt").unwrap());
            let cmd =
                format!(r#"{{"name": "probe.adopt", "args": {{"tag": {tag}, "label": "Big"}}}}"#);
            let cmd = Json::parse(cmd.as_bytes()).unwrap();
            Traversal::command(&registry, declared).references(&tree, &cmd)
        };

        let named = [
            adopted(r#"["big", "small"]"#),
            adopted("7"),
            adopted("null"),
            adopted(r#""big""#),
        ];

        let big = RecordName::new("tag", RecordId::named("big"));
        assert_eq!(
            named,
            [
                vec![],
                vec![],
                vec![],
                vec![Reference::new(Role::Ordinary, tree.clone(), big)],
            ]
        );
    }

    #[test]
    fn a_map_renames_a_holder_in_the_tree_it_redirects_and_a_record_named_twice_by_its_last_mapping()
     {
        let probe = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(probe).unwrap()).unwrap();
        let redirected = ScopeRef::new("tree/b_00000001").unwrap();
        let redirected_to = ScopeRef::new("tree/b_00000002").unwrap();
        let product = ScopeRef::new("self/probe").unwrap();

        let mapping = |type_name: &str, from: &str, id: &str, scope: &ScopeRef| {
            let from = RecordName::new(type_name, RecordId::named(from));
            Mapping::new(from, RecordId::named(id), scope.clone())
        };
        let mappings = [
            mapping("board", "b_00000001", "b_00000002", &product),
            mapping("tag", "big", "first", &redirected),
            mapping("tag", "big", "last", &redirected_to),
            mapping("run", "run_0001", "run_first", &product),
            mapping("run", "run_0001", "run_last", &product),
        ];
        let map = RecordMap::new(&registry, &mappings);
        let renamed = |command: &str, scope: &ScopeRef, cmd: &str| {
            let declared = registry.command(registry.command_id(command).unwrap());
            let cmd = Json::parse(cmd.as_bytes()).unwrap();
            Traversal::command(&registry, declared).renamed(scope, &cmd, &map)
        };

        let adopted = renamed(
            "probe.adopt",
            &redirected,
            r#"{"name": "probe.adopt", "args": {"tag": "big", "label": "Big"}}"#,
        );
        let ended = renamed(
            "probe.end",
            &product,
            r#"{"name": "probe.end", "args": {"runId": "run_0001", "endedAt": 1000}}"#,
        );

        let adopted_as = br#"{"name": "probe.adopt", "args": {"tag": "last", "label": "Big"}}"#;
        let ended_as = br#"{"name": "probe.end", "args": {"runId": "run_last", "endedAt": 1000}}"#;
        assert_eq!(adopted, Json::parse(adopted_as).unwrap());
        assert_eq!(ended, Json::parse(ended_as).unwrap());
    }

    // A registry of its own for the shapes the probe has none of: a global record keyed by a board, an overlay's records keyed by a board and by a tree's record, two fields that hold the same paths, and a command that creates a tree's record.
    fn small_registry() -> Registry {
        let document = r#"{
            "registry": "small", "version": 1, "minVersion": 1,
            "products": { "small": {} },
            "types": [
                { "type": "board", "scope": "product:small", "identity": "minted", "idSpace": "global", "governs": "tree",
                  "idPattern": "^b[0-9a-f]{1,8}$", "mint": { "prefix": "b", "alphabet": "0123456789abcdef", "length": 4 },
                  "life": true, "revivable": false, "deadRows": "keep", "origins": ["replica"], "fields": {} },
                { "type": "alias", "scope": "product:small", "identity": "keyed", "key": { "ref": "board" }, "idSpace": "global",
                  "life": true, "deadRows": "keep", "origins": ["replica"], "fields": {} },
                { "type": "node", "scope": "tree", "identity": "minted", "idSpace": "scope",
                  "idPattern": "^n[0-9a-f]{1,8}$", "mint": { "prefix": "n", "alphabet": "0123456789abcdef", "length": 4 },
                  "life": true, "revivable": false, "deadRows": "keep", "origins": ["replica"],
                  "fields": {
                      "far": { "kind": "lww", "writer": "client", "domain": { "type": "json" }, "refPaths": [
                          { "path": ["board"], "type": "board", "scope": { "kind": "origin" } },
                          { "path": ["node"], "type": "node", "scope": { "kind": "treeFrom", "path": ["board"] } } ] },
                      "near": { "kind": "lww", "writer": "client", "domain": { "type": "json" }, "refPaths": [
                          { "path": ["board"], "type": "board", "scope": { "kind": "origin" } },
                          { "path": ["node"], "type": "node", "scope": { "kind": "treeFrom", "path": ["board"] } } ] } } },
                { "type": "mark", "scope": "overlay", "identity": "keyed", "key": { "ref": "node" },
                  "life": true, "deadRows": "keep", "origins": ["replica"], "fields": {} },
                { "type": "seen", "scope": "overlay", "identity": "keyed", "key": { "ref": "board" },
                  "life": true, "deadRows": "keep", "origins": ["replica"], "fields": {} }
            ],
            "commands": [
                { "name": "small.touch", "scope": "tree", "origins": ["replica"], "serverInternal": false, "predicts": ["node"],
                  "args": { "node": { "type": "ref<node>" }, "more": { "type": "json", "optional": true } },
                  "refPaths": [ { "path": ["more", "new"], "type": "node", "scope": { "kind": "origin" }, "role": "creation" } ] }
            ]
        }"#;
        Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap()
    }

    // No vector of refs/traversal holds these shapes yet: this test and the next go when the seven the law's list names for that file stand.
    #[test]
    fn a_place_two_leaves_share_is_renamed_once_by_its_first_leaf_and_a_proposed_record_keeps_its_id()
     {
        let registry = small_registry();
        let json = |text: &str| Json::parse(text.as_bytes()).unwrap();
        let mapping = |type_name: &str, from: &str, id: &str, renamed_in: &str| {
            let from = RecordName::new(type_name, RecordId::named(from));
            Mapping::new(
                from,
                RecordId::named(id),
                ScopeRef::new(renamed_in).unwrap(),
            )
        };
        let renamed = |type_name: &str, held_in: &str, record: &str, mappings: &[Mapping]| {
            let declared = registry.type_decl(type_name).unwrap();
            let map = RecordMap::new(&registry, mappings);
            let held_in = ScopeRef::new(held_in).unwrap();
            Traversal::new(&registry, declared).renamed(&held_in, &json(record), &map)
        };

        // An alias is its own record and names its board at one place, both ids global: its own mapping stands, the first leaf's.
        let of_two_global_ids = [
            mapping("alias", "b1", "b7", "self/small"),
            mapping("board", "b1", "b2", "self/small"),
        ];
        let alias = renamed(
            "alias",
            "self/small",
            r#"{"t": "alias", "id": "b1"}"#,
            &of_two_global_ids,
        );
        assert_eq!(alias, json(r#"{"t": "alias", "id": "b7"}"#));

        // A mark is its own record and names its node at one place, both ids a scope's: again its own mapping stands.
        let of_two_scoped_ids = [
            mapping("mark", "n1", "n7", "self/overlay/b1"),
            mapping("node", "n1", "n2", "tree/b1"),
        ];
        let mark = renamed(
            "mark",
            "self/overlay/b1",
            r#"{"t": "mark", "id": "n1"}"#,
            &of_two_scoped_ids,
        );
        assert_eq!(mark, json(r#"{"t": "mark", "id": "n7"}"#));

        // A place the global pass wrote is not written again, though the id it took has a mapping in its scope.
        let of_the_id_taken = [
            mapping("board", "b1", "b2", "self/small"),
            mapping("seen", "b2", "b3", "self/overlay/b4"),
        ];
        let seen = renamed(
            "seen",
            "self/overlay/b4",
            r#"{"t": "seen", "id": "b1"}"#,
            &of_the_id_taken,
        );
        assert_eq!(seen, json(r#"{"t": "seen", "id": "b2"}"#));

        // A record a command proposes keeps the id it proposed, where the same id of a record that exists is renamed.
        let declared = registry.command(registry.command_id("small.touch").unwrap());
        let map = RecordMap::new(&registry, &[mapping("node", "n1", "n2", "tree/b1")]);
        let touch =
            json(r#"{"name": "small.touch", "args": {"node": "n1", "more": {"new": "n1"}}}"#);
        let touched = Traversal::command(&registry, declared).renamed(
            &ScopeRef::new("tree/b1").unwrap(),
            &touch,
            &map,
        );
        assert_eq!(
            touched,
            json(r#"{"name": "small.touch", "args": {"node": "n2", "more": {"new": "n1"}}}"#)
        );
    }

    #[test]
    fn an_overlay_moves_with_its_tree_a_leafs_tree_is_read_in_its_own_field_and_no_other_types_id_moves_a_tree()
     {
        let registry = small_registry();
        let json = |text: &str| Json::parse(text.as_bytes()).unwrap();
        let mapping = |type_name: &str, from: &str, id: &str, renamed_in: &str| {
            let from = RecordName::new(type_name, RecordId::named(from));
            Mapping::new(
                from,
                RecordId::named(id),
                ScopeRef::new(renamed_in).unwrap(),
            )
        };
        let renamed = |type_name: &str, held_in: &str, record: &str, mappings: &[Mapping]| {
            let declared = registry.type_decl(type_name).unwrap();
            let map = RecordMap::new(&registry, mappings);
            let held_in = ScopeRef::new(held_in).unwrap();
            Traversal::new(&registry, declared).renamed(&held_in, &json(record), &map)
        };

        // A mark in the overlay of a redirected tree names its node in the tree the redirect leads to, where the node's mapping stands.
        let of_a_redirected_tree = [
            mapping("board", "b1", "b2", "self/small"),
            mapping("node", "n1", "n2", "tree/b1"),
        ];
        let mark = renamed(
            "mark",
            "self/overlay/b1",
            r#"{"t": "mark", "id": "n1"}"#,
            &of_a_redirected_tree,
        );
        assert_eq!(mark, json(r#"{"t": "mark", "id": "n2"}"#));

        // Two fields hold the same paths: each names its node in the tree its own board names, so the nearer alone is renamed.
        let node = r#"{"t": "node", "id": "n5", "f": {
            "far": [{"board": "b5", "node": "n1"}, "1000:0:r_aaaaaaaaaaaa"],
            "near": [{"board": "b6", "node": "n1"}, "1000:0:r_aaaaaaaaaaaa"]}}"#;
        let nearer_renamed = json(
            r#"{"t": "node", "id": "n5", "f": {
            "far": [{"board": "b5", "node": "n1"}, "1000:0:r_aaaaaaaaaaaa"],
            "near": [{"board": "b6", "node": "n2"}, "1000:0:r_aaaaaaaaaaaa"]}}"#,
        );
        let of_the_nearer_tree = [mapping("node", "n1", "n2", "tree/b6")];
        let by_its_own_field = renamed("node", "tree/b1", node, &of_the_nearer_tree);
        assert_eq!(by_its_own_field, nearer_renamed);

        // An alias bears its board's id and governs no tree: its mapping moves no scope, so the node's mapping stands where it was made.
        let beside_an_alias = [
            mapping("alias", "b6", "b7", "self/small"),
            mapping("node", "n1", "n2", "tree/b6"),
        ];
        let by_the_governor_alone = renamed("node", "tree/b1", node, &beside_an_alias);
        assert_eq!(by_the_governor_alone, nearer_renamed);
    }
}
