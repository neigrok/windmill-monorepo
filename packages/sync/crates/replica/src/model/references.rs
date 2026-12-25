use std::collections::BTreeMap;

use sync_core::declarations::commands::CommandDecl;
use sync_core::declarations::identity::IdSpace;
use sync_core::declarations::leaves::{Found, Leaf, LeafBase, LeafScope, Role};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::{ScopeKind, TypeDecl};
use sync_core::id::{RecordId, ScopeRef, TreeId};
use sync_core::json::{Json, Object};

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

// One id a map renames: a record by the id it had, the id it takes, and the scope it is renamed in where a scope owns its type's ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    from: RecordName,
    id: RecordId,
    scope: Option<ScopeRef>,
}

impl Mapping {
    pub fn new(from: RecordName, id: RecordId, scope: Option<ScopeRef>) -> Self {
        Self { from, id, scope }
    }
}

// The logical id map a command's write map makes: an id of a global type is renamed in every scope, and an id a scope owns in that scope alone, so a record's name leads to each scope that renames it.
#[derive(Debug)]
pub struct RecordMap {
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
            global,
            scoped: BTreeMap::new(),
            governors,
        };
        for mapping in mappings.iter().filter(|mapping| !is_global(mapping)) {
            let Some(scope) = &mapping.scope else {
                continue;
            };
            let owner = map.scope(scope);
            let renamed_in = map.scoped.entry(mapping.from.clone()).or_default();
            renamed_in.push((owner, mapping.id.clone()));
        }

        map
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

// E-8's one traversal: the leaves a registry compiled for a record's type or for a command, each with the way to what its base names. A holder is a delta, a row or a guard as the wire carries one, or a command with its arguments.
pub struct Traversal<'r> {
    registry: &'r Registry,
    leaves: Vec<(&'r Leaf, Vec<Step>)>,
}

impl<'r> Traversal<'r> {
    // A record's: its id, each part of a tuple id, and each field's value in its register.
    pub fn new(registry: &'r Registry, declared: &'r TypeDecl) -> Self {
        let leaves = declared.leaves().iter().map(|leaf| {
            let base = match leaf.base() {
                LeafBase::Id => vec![Step::Member("id".into())],
                LeafBase::IdPart(index) => vec![Step::Member("id".into()), Step::Item(index)],
                LeafBase::Field(field) => {
                    let Some(field) = declared.field_by_id(field) else {
                        unreachable!("a type's leaf starts from a field of that type");
                    };
                    vec![
                        Step::Member("f".into()),
                        Step::Member(field.name().into()),
                        Step::Item(0),
                    ]
                }
                LeafBase::Arguments => unreachable!("a type's leaf starts from its record"),
            };
            (leaf, base)
        });

        Self {
            registry,
            leaves: leaves.collect(),
        }
    }

    // A command's: every leaf of its declaration starts from its arguments.
    pub fn command(registry: &'r Registry, declared: &'r CommandDecl) -> Self {
        let arguments = [Step::Member("args".into())];
        let leaves = declared.leaves().iter().map(|leaf| (leaf, arguments.to_vec()));

        Self {
            registry,
            leaves: leaves.collect(),
        }
    }

    // D-10: the scope a leaf's record lives in, seen from its holder's. None where a treeFrom source holds no id, and where a holder is read outside the tree its declaration lives in.
    pub fn scope(&self, leaf: &Leaf, holder_scope: &ScopeRef, holder: &Json) -> Option<ScopeRef> {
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
                let (source, base) = declared
                    .filter(|(other, _)| other.base() == leaf.base())
                    .find(|(other, _)| other.path() == &**path)?;
                let Found::Value(tree) = source.find(Step::find(base, holder)?) else {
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

    // Each record the holder names in `scope`, with the way to its id, in the leaves' order: a leaf whose id or whose scope the holder does not give names nothing.
    pub fn located(&self, scope: &ScopeRef, holder: &Json) -> Vec<(Vec<Step>, Reference)> {
        let mut located = Vec::new();
        for (leaf, base) in &self.leaves {
            let Some(Found::Value(id)) = Step::find(base, holder).map(|root| leaf.find(root))
            else {
                continue;
            };

            // A record's own id in whatever shape it takes, a tuple included; any other leaf holds a string.
            let id = match leaf.role() {
                Role::Identity => RecordId::new(id).ok(),
                Role::Ordinary | Role::Creation => id.as_str().map(RecordId::named),
            };
            let Some(id) = id else {
                continue;
            };
            let Some(lives_in) = self.scope(leaf, scope, holder) else {
                continue;
            };

            let target = self.registry.type_decl_by_id(leaf.target());
            let path = leaf.path().iter().map(|name| Step::Member(name.clone()));
            let place: Vec<Step> = base.iter().cloned().chain(path).collect();
            let reference =
                Reference::new(leaf.role(), lives_in, RecordName::new(target.name(), id));
            located.push((place, reference));
        }

        located
    }

    pub fn references(&self, scope: &ScopeRef, holder: &Json) -> Vec<Reference> {
        self.located(scope, holder).into_iter().map(|(_, reference)| reference).collect()
    }

    // The holder as a map renames it: the ids of global types first, then the ids one scope owns, read again from what the first pass wrote, so that a treeFrom scope follows its renamed tree. A pass reads every leaf before it writes one, so no mapping feeds another; a place two leaves share is written once; no map renames a creation.
    pub fn renamed(&self, scope: &ScopeRef, holder: &Json, map: &RecordMap) -> Json {
        let mut global = BTreeMap::new();
        for (place, reference) in self.located(scope, holder) {
            if reference.role() == Role::Creation {
                continue;
            }
            if let Some(id) = map.global_id(reference.name()) {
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

        let mapping = |type_name: &str, from: &str, id: &str, scope: Option<&ScopeRef>| {
            let from = RecordName::new(type_name, RecordId::named(from));
            Mapping::new(from, RecordId::named(id), scope.cloned())
        };
        let mappings = [
            mapping("board", "b_00000001", "b_00000002", None),
            mapping("tag", "big", "first", Some(&redirected)),
            mapping("tag", "big", "last", Some(&redirected_to)),
            mapping("run", "run_0001", "run_first", None),
            mapping("run", "run_0001", "run_last", None),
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
}
