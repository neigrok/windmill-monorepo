use crate::declarations::commands::{ArgumentDecl, ArgumentKind, CommandDecl};
use crate::declarations::domain::{Domain, Shape};
use crate::declarations::identity::{IdRule, Identity};
use crate::declarations::names::{Name, Names};
use crate::declarations::reader::Members;
use crate::declarations::types::{ScopeKind, TypeDecl};
use crate::errors::{RegistryError, ValueFault, Violation};
use crate::id::{FieldId, ProductId, TypeId};
use crate::json::Json;

// E-8: one place a declaration holds an identity: the engine's base, then the registry's literal path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaf {
    name: Box<str>,
    base: LeafBase,
    path: Box<[Box<str>]>,
    target: TypeId,
    scope: LeafScope,
    nullable: bool,
    role: Role,
    annotated: bool,
}

// What a leaf's path starts from: a record's own id or one part of it, a field's value, or a command's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafBase {
    Id,
    IdPart(usize),
    Field(FieldId),
    Arguments,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeafScope {
    Origin,
    Fixed(ProductId),
    TreeFrom(Box<[Box<str>]>),
}

// What a leaf's id is to its holder: the record's own, a record it refers to, or one a command proposes to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Identity,
    Ordinary,
    Creation,
}

// A leaf in a holder: nothing, null on the way, null, a value, or a non-object where the path goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found<'a> {
    Absent,
    OuterNull,
    Null,
    Value(&'a Json),
    Malformed,
}

impl<'a> Found<'a> {
    // The id a leaf holds: None where it names nothing, and a fault where the holder breaks the declaration.
    pub fn id(self, nullable: bool) -> Result<Option<&'a Json>, ValueFault> {
        match self {
            Self::Absent | Self::OuterNull => Ok(None),
            Self::Null if nullable => Ok(None),
            Self::Null => Err(ValueFault::Null),
            Self::Malformed => Err(ValueFault::UnderNonObject),
            Self::Value(id) => Ok(Some(id)),
        }
    }
}

impl Leaf {
    pub fn new(
        name: &str,
        base: LeafBase,
        path: Box<[Box<str>]>,
        target: TypeId,
        scope: LeafScope,
    ) -> Self {
        Self {
            name: name.into(),
            base,
            path,
            target,
            scope,
            nullable: false,
            role: Role::Ordinary,
            annotated: false,
        }
    }

    pub fn with_role(self, role: Role) -> Self {
        Self { role, ..self }
    }

    pub fn with_nullable(self, nullable: bool) -> Self {
        Self { nullable, ..self }
    }

    pub fn annotated(self) -> Self {
        Self {
            annotated: true,
            ..self
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn base(&self) -> LeafBase {
        self.base
    }

    pub fn path(&self) -> &[Box<str>] {
        &self.path
    }

    pub fn target(&self) -> TypeId {
        self.target
    }

    pub fn scope(&self) -> &LeafScope {
        &self.scope
    }

    pub fn nullable(&self) -> bool {
        self.nullable
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn is_annotated(&self) -> bool {
        self.annotated
    }

    // The leaf below `root`, the value its base names: a record's id or a part of it, a field's value, or a command's arguments.
    pub fn find<'a>(&self, root: &'a Json) -> Found<'a> {
        let mut node = root;
        for step in &self.path {
            match node {
                Json::Null => return Found::OuterNull,
                Json::Object(object) => {
                    let Some(inner) = object.get(step) else {
                        return Found::Absent;
                    };
                    node = inner;
                }
                Json::Bool(_) | Json::Number(_) | Json::String(_) | Json::Array(_) => {
                    return Found::Malformed;
                }
            }
        }

        match node {
            Json::Null => Found::Null,
            Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_) => Found::Value(node),
        }
    }

    pub fn overlaps(&self, other: &Leaf) -> bool {
        let shorter = self.path.len().min(other.path.len());
        self.path[..shorter] == other.path[..shorter]
    }
}

// The declaration a `refPaths` list annotates: a field's value or a command's arguments.
pub enum Holder<'a> {
    Field {
        field: FieldId,
        domain: Option<&'a Domain>,
        scope: ScopeKind,
    },
    Command {
        arguments: &'a [ArgumentDecl],
        predicts: &'a [TypeId],
        scope: ScopeKind,
    },
}

impl Holder<'_> {
    pub fn base(&self) -> LeafBase {
        match self {
            Self::Field { field, .. } => LeafBase::Field(*field),
            Self::Command { .. } => LeafBase::Arguments,
        }
    }

    pub fn scope(&self) -> ScopeKind {
        match self {
            Self::Field { scope, .. } | Self::Command { scope, .. } => *scope,
        }
    }

    pub fn members(&self) -> &'static [&'static str] {
        match self {
            Self::Field { .. } => &["path", "type", "scope", "nullable"],
            Self::Command { .. } => &["path", "type", "scope", "nullable", "role"],
        }
    }

    // The domain a path reaches, None where the value's shape is open.
    pub fn domain_at(
        &self,
        path: &[Box<str>],
        place: &str,
    ) -> Result<Option<&Domain>, RegistryError> {
        match self {
            Self::Field { domain: None, .. } => Ok(None),
            Self::Field {
                domain: Some(domain),
                ..
            } => domain.along(path).map_err(|step| {
                let outside = path[..=step].join(".");
                RegistryError::new(place, Violation::PathOutsideDomain(outside.into()))
            }),
            Self::Command { arguments, .. } => {
                let name = &path[0];
                let Some(argument) = arguments.iter().find(|argument| argument.name() == &**name)
                else {
                    return Err(RegistryError::new(
                        place,
                        Violation::UndeclaredArgument(name.clone()),
                    ));
                };
                if argument.kind() != ArgumentKind::Json {
                    return Err(RegistryError::new(
                        place,
                        Violation::RefPathsIntoScalar(name.clone()),
                    ));
                }
                let Some(domain) = argument.domain() else {
                    return Ok(None);
                };
                domain.along(&path[1..]).map_err(|step| {
                    let outside = path[..=step + 1].join(".");
                    RegistryError::new(place, Violation::PathOutsideDomain(outside.into()))
                })
            }
        }
    }
}

// The load rules for the leaves of each declaration, against the registry's parsed types.
pub struct LeafCompiler<'a> {
    names: &'a Names<'a>,
    types: &'a [TypeDecl],
    governor: Option<TypeId>,
}

impl<'a> LeafCompiler<'a> {
    pub fn new(names: &'a Names<'a>, types: &'a [TypeDecl], governor: Option<TypeId>) -> Self {
        Self {
            names,
            types,
            governor,
        }
    }

    // A record's own id (none for a singleton), what its key names, each `ref` field, then each field's refPaths. Admission checks these as values (E-8), so the leaves serve a client's one traversal.
    pub fn type_leaves(
        &self,
        declared: &TypeDecl,
        document: &Json,
    ) -> Result<Vec<Leaf>, RegistryError> {
        let place = format!("types.{}", declared.name());
        let holder_scope = declared.scope();

        let mut leaves = Vec::new();
        match declared.identity() {
            Identity::Singleton { .. } => {}
            Identity::Minted { .. } | Identity::Derived { .. } | Identity::Keyed { .. } => {
                // A record's own id lives where the record does.
                let scope = LeafScope::Origin;
                let own = Leaf::new("id", LeafBase::Id, Box::default(), declared.id(), scope);
                leaves.push(own.with_role(Role::Identity));
            }
        }
        match declared.identity() {
            Identity::Keyed {
                key: IdRule::Ref(target),
                ..
            } => {
                let key_place = format!("{place}.key");
                let target_type = &self.types[target.index()];
                let scope = LeafScope::origin(&key_place, target_type, holder_scope)?;

                let key = Leaf::new("key", LeafBase::Id, Box::default(), *target, scope);
                leaves.push(key);
            }
            Identity::Keyed {
                key: IdRule::Tuple(parts),
                ..
            } => {
                for (index, part) in parts.iter().enumerate() {
                    let name = format!("key.{}", part.name());
                    let part_place = format!("{place}.{name}");
                    let target_type = &self.types[part.target().index()];
                    let scope = LeafScope::origin(&part_place, target_type, holder_scope)?;

                    let base = LeafBase::IdPart(index);
                    let key_part = Leaf::new(&name, base, Box::default(), part.target(), scope);
                    leaves.push(key_part);
                }
            }
            Identity::Keyed {
                key: IdRule::Scalar(_),
                ..
            }
            | Identity::Minted { .. }
            | Identity::Derived { .. }
            | Identity::Singleton { .. } => {}
        }

        for field in declared.fields() {
            if let Some(target) = field.target().filter(|_| field.kind().holds_ids()) {
                let field_place = format!("{place}.{}", field.name());
                let target_type = &self.types[target.index()];
                let scope = LeafScope::origin(&field_place, target_type, holder_scope)?;

                let base = LeafBase::Field(field.id());
                let held = Leaf::new(field.name(), base, Box::default(), target, scope);
                let nullable = field.domain().is_some_and(|domain| domain.nullable());
                leaves.push(held.with_nullable(nullable));
            }

            let ref_paths = document
                .get("fields")
                .and_then(|fields| fields.get(field.name()))
                .and_then(|field| field.get("refPaths"));
            let Some(ref_paths) = ref_paths else {
                continue;
            };
            let holder = Holder::Field {
                field: field.id(),
                domain: field.domain(),
                scope: holder_scope,
            };
            let ref_paths_place = format!("{place}.{}.refPaths", field.name());
            let annotated = self.compile(ref_paths, &ref_paths_place, &holder, &[])?;
            leaves.extend(annotated);
        }

        Ok(leaves)
    }

    // A command's leaves: each ref<type> argument, then its refPaths.
    pub fn command_leaves(
        &self,
        declared: &CommandDecl,
        document: &Json,
    ) -> Result<Vec<Leaf>, RegistryError> {
        let place = format!("commands.{}", declared.name());

        let mut leaves = Vec::new();
        for argument in declared.arguments() {
            let ArgumentKind::Ref(target) = argument.kind() else {
                continue;
            };
            let argument_place = format!("{place}.args.{}", argument.name());
            let target_type = &self.types[target.index()];
            let scope = LeafScope::origin(&argument_place, target_type, declared.scope())?;

            let path = Box::new([Box::from(argument.name())]);
            let held = Leaf::new(argument.name(), LeafBase::Arguments, path, target, scope);
            leaves.push(held);
        }

        let Some(ref_paths) = document.get("refPaths") else {
            return Ok(leaves);
        };
        let holder = Holder::Command {
            arguments: declared.arguments(),
            predicts: declared.predicts(),
            scope: declared.scope(),
        };
        let ref_paths_place = format!("{place}.refPaths");
        let annotated = self.compile(ref_paths, &ref_paths_place, &holder, &leaves)?;
        leaves.extend(annotated);

        Ok(leaves)
    }

    // The annotated leaves of `ref_paths`, which neither overlap each other nor the declaration's `shorthands`.
    pub fn compile(
        &self,
        ref_paths: &Json,
        place: &str,
        holder: &Holder<'_>,
        shorthands: &[Leaf],
    ) -> Result<Vec<Leaf>, RegistryError> {
        let Some(items) = ref_paths.as_array().filter(|items| !items.is_empty()) else {
            let violation = Violation::Expected {
                expected: "refPaths as a nonempty array",
                found: ref_paths.clone(),
            };
            return Err(RegistryError::new(place, violation));
        };

        let mut leaves = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let members = Members::new(item, &format!("{place}[{index}]"), holder.members())?;
            let path = members.path("path")?;
            let name = path.join(".");
            let leaf_place = format!("{place}.{name}");

            let target = self.names.type_id(members.name("type", Name::Member)?, &leaf_place)?;
            let target_type = &self.types[target.index()];
            let tuple_keyed = matches!(
                target_type.identity(),
                Identity::Keyed {
                    key: IdRule::Tuple(_),
                    ..
                }
            );
            if tuple_keyed {
                return Err(RegistryError::new(
                    &leaf_place,
                    Violation::TupleLeaf(target_type.name().into()),
                ));
            }
            let nullable = members.truth("nullable")?;
            let role = members.string("role")?;
            if let Some(other) = role.filter(|role| *role != "creation") {
                return Err(RegistryError::new(
                    &leaf_place,
                    Violation::NotOneOf(other.into(), "creation"),
                ));
            }
            let role = role.map_or(Role::Ordinary, |_| Role::Creation);
            let domain = holder.domain_at(&path, &leaf_place)?;
            let holds_string = domain.is_none_or(|domain| {
                matches!(
                    domain.shape(),
                    Shape::String { .. } | Shape::Id | Shape::Json
                )
            });
            if !holds_string {
                return Err(RegistryError::new(&leaf_place, Violation::LeafDomain));
            }
            let scope = LeafScope::new(
                members.required("scope")?,
                &leaf_place,
                target_type,
                holder.scope(),
                self.names,
            )?;

            let leaf = Leaf::new(&name, holder.base(), path, target, scope)
                .with_nullable(nullable)
                .with_role(role);
            leaves.push(leaf.annotated());
        }

        for (index, leaf) in leaves.iter().enumerate() {
            let mut others = shorthands.iter().chain(&leaves[index + 1..]);
            if let Some(other) = others.find(|other| other.overlaps(leaf)) {
                let violation =
                    Violation::OverlappingLeaves(leaf.name().into(), other.name().into());
                return Err(RegistryError::new(place, violation));
            }
        }
        let declared: Vec<&Leaf> = shorthands.iter().chain(&leaves).collect();
        for leaf in &leaves {
            self.check_tree_source(leaf, &declared, place)?;
        }
        if let Holder::Command { predicts, .. } = holder {
            for leaf in leaves.iter().filter(|leaf| leaf.role() == Role::Creation) {
                let target_type = &self.types[leaf.target().index()];
                if !target_type.identity().is_born() {
                    return Err(RegistryError::new(
                        place,
                        Violation::CreationUnborn(target_type.name().into()),
                    ));
                }
                if !predicts.contains(&leaf.target()) {
                    return Err(RegistryError::new(
                        place,
                        Violation::CreationUnpredicted(target_type.name().into()),
                    ));
                }
            }
        }

        Ok(leaves)
    }

    // A treeFrom scope names an ordinary leaf of the same declaration holding a governing id.
    pub fn check_tree_source(
        &self,
        leaf: &Leaf,
        declared: &[&Leaf],
        place: &str,
    ) -> Result<(), RegistryError> {
        let LeafScope::TreeFrom(path) = leaf.scope() else {
            return Ok(());
        };

        let source = declared.iter().find(|other| other.path() == &**path);
        let governed = source.is_some_and(|source| {
            Some(source.target()) == self.governor && source.role() == Role::Ordinary
        });
        if !governed {
            let violation = Violation::TreeFromSource(leaf.name().into(), path.join(".").into());
            return Err(RegistryError::new(place, violation));
        }

        Ok(())
    }
}

impl LeafScope {
    // D-10: where the target's type lives, seen from its holder's scope; a holder outside every tree names no tree's and no overlay's type so. A key part, a `ref` field and a `ref<type>` argument name their records so, as an `origin` leaf of refPaths does.
    pub fn origin(
        place: &str,
        target: &TypeDecl,
        holder_scope: ScopeKind,
    ) -> Result<Self, RegistryError> {
        if target.scope().is_local() && !holder_scope.is_local() {
            let violation = Violation::OriginNamesNoTree(target.name().into());
            return Err(RegistryError::new(place, violation));
        }

        Ok(Self::Origin)
    }

    // D-10: `origin` from the holder's scope, `fixed` one product's scope, `treeFrom` the tree a leaf names.
    pub fn new(
        document: &Json,
        place: &str,
        target: &TypeDecl,
        holder_scope: ScopeKind,
        names: &Names<'_>,
    ) -> Result<Self, RegistryError> {
        let kind = document.get("kind").and_then(Json::as_str).unwrap_or_default();
        let place = format!("{place}.scope");

        match kind {
            "origin" => {
                Members::new(document, &place, &["kind"])?;
                Self::origin(&place, target, holder_scope)
            }
            "fixed" => {
                let members = Members::new(document, &place, &["kind", "value"])?;
                let value = members.required_string("value")?;
                let product =
                    value.strip_prefix("self/").filter(|product| Name::Product.admits(product));
                let Some(product) = product else {
                    return Err(RegistryError::new(
                        &place,
                        Violation::FixedScope(value.into()),
                    ));
                };
                let product = names.product_id(product, &place)?;
                if target.scope() != ScopeKind::Product(product) {
                    let violation =
                        Violation::FixedScopeElsewhere(target.name().into(), value.into());
                    return Err(RegistryError::new(&place, violation));
                }
                Ok(Self::Fixed(product))
            }
            "treeFrom" => {
                let members = Members::new(document, &place, &["kind", "path"])?;
                let path = members.path("path")?;
                if !target.scope().is_local() {
                    return Err(RegistryError::new(
                        &place,
                        Violation::TreeFromProductType(target.name().into()),
                    ));
                }
                Ok(Self::TreeFrom(path))
            }
            other => Err(RegistryError::new(
                &place,
                Violation::NotOneOf(other.into(), "origin, fixed or treeFrom"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarations::registry::Registry;

    #[test]
    fn a_holder_outside_every_tree_names_no_tree_record_by_a_key_a_ref_field_or_a_ref_argument() {
        let sound = r#"{
            "registry": "mini", "version": 2, "minVersion": 1, "products": {"p": {}},
            "types": [
                {"type": "board", "scope": "product:p", "identity": "minted", "idSpace": "global",
                 "idPattern": "^b_[0-9a-f]{8}$", "mint": {"prefix": "b_", "alphabet": "0123456789abcdef", "length": 8},
                 "life": true, "revivable": false, "deadRows": "keep", "governs": "tree", "origins": ["replica"],
                 "fields": {}},
                {"type": "node", "scope": "tree", "identity": "derived", "idSpace": "scope",
                 "idDomain": {"type": "string", "unit": "chars", "min": 1, "max": 8}, "derive": {"fallback": "node"},
                 "mint": {"prefix": "", "alphabet": "ab", "length": 4}, "life": true, "revivable": true,
                 "deadRows": "keep", "origins": ["replica"], "fields": {}},
                {"type": "pin", "scope": "product:p", "identity": "keyed", "idPattern": "^p[0-9]$",
                 "life": false, "origins": ["replica"], "fields": {"step": {"kind": "lww", "writer": "client"}}}
            ],
            "commands": [
                {"name": "p.grow", "scope": "product:p", "origins": ["replica"], "serverInternal": false, "args": {}}
            ]
        }"#;
        let refusal = |document: &str| {
            let document = Json::parse(document.as_bytes()).unwrap();
            Registry::load(&document).err()
        };
        let naming_a_node =
            |declared: &str, naming: &str| refusal(&sound.replacen(declared, naming, 1));

        let refusals = [
            refusal(sound),
            naming_a_node(r#""idPattern": "^p[0-9]$""#, r#""key": {"ref": "node"}"#),
            naming_a_node(
                r#""idPattern": "^p[0-9]$""#,
                r#""key": {"tuple": [{"name": "tree", "ref": "board"}, {"name": "step", "ref": "node"}]}"#,
            ),
            naming_a_node(
                r#""writer": "client""#,
                r#""writer": "client", "ref": "node""#,
            ),
            naming_a_node(
                r#""args": {}"#,
                r#""args": {"step": {"type": "ref<node>"}}"#,
            ),
        ];

        let names_no_tree = |place: &str| {
            let violation = Violation::OriginNamesNoTree("node".into());
            Some(RegistryError::new(place, violation))
        };
        assert_eq!(
            refusals,
            [
                None,
                names_no_tree("types.pin.key"),
                names_no_tree("types.pin.key.step"),
                names_no_tree("types.pin.step"),
                names_no_tree("commands.p.grow.args.step"),
            ]
        );
    }
}
