use crate::clock::EpochMs;
use crate::declarations::commands::{ArgumentDecl, ArgumentKind};
use crate::declarations::fields::{FieldDecl, FieldKind};
use crate::declarations::identity::{IdRule, Identity};
use crate::declarations::leaves::{Found, Leaf, LeafBase, LeafScope};
use crate::declarations::products::ProductDecl;
use crate::declarations::registry::Registry;
use crate::declarations::types::{ScopeKind, TypeDecl};
use crate::errors::{ForeignDeclaration, ValueError, ValueFault};
use crate::id::{CommandId, ProductName, ScopeRef};
use crate::json::Json;
use crate::seq::Serial;

pub fn check_epoch_ms(value: &Json) -> Result<(), ValueError> {
    if EpochMs::parse(value).is_none() {
        return Err(ValueError::new(ValueFault::NotEpochMs(value.kind())));
    }

    Ok(())
}

pub fn check_serial(value: &Json) -> Result<(), ValueError> {
    if Serial::parse(value).is_none() {
        return Err(ValueError::new(ValueFault::NotASerial(value.kind())));
    }

    Ok(())
}

// Values against the registry's declarations, each refusal naming where it sits and why.
impl Registry {
    // D-4: a declared product's scope, or a tree's or overlay's whose id the governing type mints; none for any other.
    pub fn scope_kind(&self, scope: &ScopeRef) -> Option<ScopeKind> {
        let (tree, kind) = match scope {
            ScopeRef::Product(product) => {
                return self.product_id(product.as_str()).map(ScopeKind::Product);
            }
            ScopeRef::Device(_) => return None,
            ScopeRef::Tree(tree) => (tree, ScopeKind::Tree),
            ScopeRef::Overlay(tree) => (tree, ScopeKind::Overlay),
        };

        let governor = self.types().get(self.governor()?.index())?;
        let tree_id = Json::String(tree.as_str().into());
        self.check_id(governor, &tree_id).ok()?;
        Some(kind)
    }

    // The product a scope the registry holds is one of: its own, and of a tree or its overlay the one whose record governs it.
    pub fn scope_product(&self, scope: &ScopeRef) -> Option<&ProductDecl> {
        self.scope_kind(scope)?;
        self.owning_product(scope)
    }

    // The product a scope belongs to, whether or not the registry holds the scope itself: a product's own scope and its device scope are that product's, and a tree or its overlay is the product's whose type governs trees, whatever tree it names. What outlives its scope is read by it: a stored notice.
    pub fn owning_product(&self, scope: &ScopeRef) -> Option<&ProductDecl> {
        let product = match scope {
            ScopeRef::Product(product) | ScopeRef::Device(product) => {
                self.product_id(product.as_str())?
            }
            ScopeRef::Tree(_) | ScopeRef::Overlay(_) => {
                self.type_decl_by_id(self.governor()?).scope().product()?
            }
        };

        Some(self.product(product))
    }

    // Whether what is written in a scope is a product's: its own scope's, or a tree's of the type it governs trees by.
    pub fn owns(&self, product: &ProductName, scope: &ScopeRef) -> bool {
        self.owning_product(scope).is_some_and(|owning| owning.name() == product)
    }

    // D-8: an id of the type, followed through keys down to the singleton, pattern or domain ids they name.
    pub fn check_id(&self, declared: &TypeDecl, id: &Json) -> Result<(), ValueError> {
        if let Err(foreign) = self.check_declared(declared) {
            let fault = ValueFault::ForeignType(Box::new(foreign));
            return Err(ValueError::new(fault));
        }

        let mut unchecked: Vec<(&TypeDecl, &Json, Vec<&str>)> = vec![(declared, id, Vec::new())];
        while let Some((declared, id, at)) = unchecked.pop() {
            match declared.identity() {
                Identity::Singleton { id: singleton, .. } => {
                    if id.as_str() != Some(singleton) {
                        let fault = ValueFault::NotTheSingleton(singleton.clone());
                        return Err(ValueError::new(fault).within_path(&at));
                    }
                }
                Identity::Minted { pattern, .. } => {
                    pattern
                        .check_id(id)
                        .map_err(|fault| ValueError::new(fault).within_path(&at))?;
                }
                Identity::Derived { ids, .. }
                | Identity::Keyed {
                    key: IdRule::Scalar(ids),
                    ..
                } => {
                    ids.check(id).map_err(|fault| ValueError::new(fault).within_path(&at))?;
                }
                Identity::Keyed {
                    key: IdRule::Ref(target),
                    ..
                } => unchecked.push((self.type_decl_by_id(*target), id, at)),
                Identity::Keyed {
                    key: IdRule::Tuple(parts),
                    ..
                } => {
                    let Some(ids) = id.as_array().filter(|ids| ids.len() == parts.len()) else {
                        let fault = ValueFault::TupleParts(parts.len());
                        return Err(ValueError::new(fault).within_path(&at));
                    };
                    for (part, part_id) in parts.iter().zip(ids).rev() {
                        let mut part_at = at.clone();
                        part_at.push(part.name());
                        unchecked.push((self.type_decl_by_id(part.target()), part_id, part_at));
                    }
                }
            }
        }

        Ok(())
    }

    // A reference to a record of `target`: its id, or null where the reference may be empty.
    pub fn check_reference(
        &self,
        target: &TypeDecl,
        nullable: bool,
        value: &Json,
    ) -> Result<(), ValueError> {
        match value {
            Json::Null if nullable => Ok(()),
            Json::Null => Err(ValueError::new(ValueFault::Null)),
            Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_) => self.check_id(target, value),
        }
    }

    // A field's value by its kind, and for a value kind by its ref, domain, bounds and typed leaves.
    pub fn check_field_value(&self, field: &FieldDecl, value: &Json) -> Result<(), ValueError> {
        let Some(owner) = self.owner(field) else {
            let foreign = ForeignDeclaration::new(
                field.name(),
                self.fingerprint(),
                field.registry_fingerprint(),
            );
            let fault = ValueFault::ForeignField(Box::new(foreign));
            return Err(ValueError::new(fault));
        };

        match field.kind() {
            FieldKind::Ranked(ranks) => {
                let ranked = value.as_str().is_some_and(|text| ranks.contains_key(text));
                if !ranked {
                    return Err(ValueError::new(ValueFault::NotRanked(value.kind())));
                }
                Ok(())
            }
            FieldKind::Time => check_epoch_ms(value),
            FieldKind::Serial(_) => check_serial(value),
            FieldKind::Text => {
                if value.as_str().is_none() {
                    return Err(ValueError::new(ValueFault::NotAString(value.kind())));
                }
                Ok(())
            }
            FieldKind::Lww | FieldKind::Fww | FieldKind::Const => {
                if let Some(target) = field.target() {
                    let nullable = field.domain().is_some_and(|domain| domain.nullable());
                    self.check_reference(self.type_decl_by_id(target), nullable, value)?;
                }
                if let Some(domain) = field.domain() {
                    domain.check(value)?;
                }
                if let Some(bounds) = field.bounds().filter(|_| !matches!(value, Json::Null)) {
                    bounds.check(value)?;
                }

                self.check_leaves(owner.leaves(), LeafBase::Field(field.id()), value)
            }
        }
    }

    pub fn check_argument(&self, argument: &ArgumentDecl, value: &Json) -> Result<(), ValueError> {
        match argument.kind() {
            ArgumentKind::Time | ArgumentKind::Instant => check_epoch_ms(value),
            ArgumentKind::Ref(target) => self.check_id(self.type_decl_by_id(target), value),
            ArgumentKind::Json => argument.domain().map_or(Ok(()), |domain| domain.check(value)),
        }
    }

    // A command's arguments: only declared ones, every required one, each of its kind, and its typed leaves.
    pub fn check_arguments(
        &self,
        command_id: CommandId,
        arguments: &Json,
    ) -> Result<(), ValueError> {
        let command = self.command(command_id);
        let Json::Object(given) = arguments else {
            return Err(ValueError::new(ValueFault::NotAnObject(arguments.kind())));
        };

        if given.members().iter().any(|(name, _)| command.argument(name).is_none()) {
            return Err(ValueError::new(ValueFault::UnknownArgument));
        }
        let absent = command
            .arguments()
            .iter()
            .find(|argument| !argument.optional() && given.get(argument.name()).is_none());
        if let Some(absent) = absent {
            return Err(ValueError::new(ValueFault::MissingArgument(
                absent.name().into(),
            )));
        }
        for argument in command.arguments() {
            let Some(value) = given.get(argument.name()) else {
                continue;
            };
            self.check_argument(argument, value).map_err(|error| error.within(argument.name()))?;
        }

        self.check_leaves(command.leaves(), LeafBase::Arguments, arguments)
    }

    // E-8: each annotated leaf of `base` holds a string id of its type, null only where nullable; a treeFrom names its tree.
    pub fn check_leaves(
        &self,
        leaves: &[Leaf],
        base: LeafBase,
        root: &Json,
    ) -> Result<(), ValueError> {
        for leaf in leaves.iter().filter(|leaf| leaf.is_annotated() && leaf.base() == base) {
            let found = leaf.find(root).id(leaf.nullable());
            let Some(id) = found.map_err(|fault| ValueError::new(fault).within(leaf.name()))?
            else {
                continue;
            };
            if !matches!(id, Json::String(_)) {
                let fault = ValueFault::NotAStringId(id.kind());
                return Err(ValueError::new(fault).within(leaf.name()));
            }
            let target = self.type_decl_by_id(leaf.target());
            self.check_id(target, id).map_err(|error| error.within(leaf.name()))?;

            let LeafScope::TreeFrom(path) = leaf.scope() else {
                continue;
            };
            let source =
                leaves.iter().find(|other| other.base() == base && other.path() == &**path);
            let names_tree =
                source.is_some_and(|source| matches!(source.find(root), Found::Value(_)));
            if !names_tree {
                let fault = ValueFault::NamesNoTree(path.join(".").into());
                return Err(ValueError::new(fault).within(leaf.name()));
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_leaf_holds_a_string_id_and_no_null_even_where_its_key_leads_to_a_tuple() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "cell", "scope": "product:p", "identity": "keyed", "idPattern": "^c[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {}},
                    {"type": "pair", "scope": "product:p", "identity": "keyed",
                     "key": {"tuple": [{"name": "left", "ref": "cell"}, {"name": "right", "ref": "cell"}]},
                     "life": false, "origins": ["replica"], "fields": {}},
                    {"type": "wrap", "scope": "product:p", "identity": "keyed", "key": {"ref": "pair"},
                     "life": false, "origins": ["replica"], "fields": {}},
                    {"type": "holder", "scope": "product:p", "identity": "keyed", "idPattern": "^h$",
                     "life": false, "origins": ["replica"],
                     "fields": {"data": {"kind": "lww", "writer": "client", "domain": {"type": "json"},
                                         "refPaths": [{"path": ["p"], "type": "wrap", "scope": {"kind": "origin"}}]}}}
                ]
            }"#,
        )
        .unwrap();
        let registry = Registry::load(&document).unwrap();
        let holder = registry.type_decl("holder").unwrap();
        let wrap = registry.type_decl("wrap").unwrap();
        let data = holder.field("data").unwrap();

        let tuple = Json::parse(br#"["c1", "c2"]"#).unwrap();
        let off_pattern = Json::parse(br#"["c1", "x9"]"#).unwrap();
        let held = Json::parse(br#"{"p": ["c1", "c2"]}"#).unwrap();
        let null = Json::parse(br#"{"p": null}"#).unwrap();

        assert_eq!(registry.check_id(wrap, &tuple), Ok(()));
        assert_eq!(
            registry.check_id(wrap, &off_pattern),
            Err(ValueError::new(ValueFault::OffPattern("^c[0-9]$".into())).within("right"))
        );
        assert_eq!(
            registry.check_field_value(data, &held),
            Err(ValueError::new(ValueFault::NotAStringId("an array")).within("p"))
        );
        assert_eq!(
            registry.check_field_value(data, &null),
            Err(ValueError::new(ValueFault::Null).within("p"))
        );
    }

    #[test]
    fn a_step_names_its_tree_only_through_the_leaf_its_tree_from_names() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "board", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^b_[0-9a-f]{8}$", "mint": {"prefix": "b_", "alphabet": "0123456789abcdef", "length": 8},
                     "life": true, "revivable": false, "deadRows": "keep", "governs": "tree", "origins": ["replica"],
                     "fields": {"route": {"kind": "lww", "writer": "client", "domain": {"type": "json"},
                                          "refPaths": [
                                              {"path": ["from"], "type": "board", "scope": {"kind": "fixed", "value": "self/p"}},
                                              {"path": ["tree"], "type": "board", "scope": {"kind": "fixed", "value": "self/p"}},
                                              {"path": ["step"], "type": "node", "scope": {"kind": "treeFrom", "path": ["tree"]}}
                                          ]}}},
                    {"type": "node", "scope": "tree", "identity": "derived", "idSpace": "scope",
                     "idDomain": {"type": "string", "unit": "chars", "min": 1, "max": 8}, "derive": {"fallback": "node"},
                     "mint": {"prefix": "", "alphabet": "ab", "length": 4}, "life": true, "revivable": true,
                     "deadRows": "keep", "origins": ["replica"], "fields": {}}
                ]
            }"#,
        )
        .unwrap();
        let registry = Registry::load(&document).unwrap();
        let route = registry.type_decl("board").unwrap().field("route").unwrap();

        let routes = [
            br#"{"from": "b_00000001", "tree": "b_00000002", "step": "oak"}"#.as_slice(),
            br#"{"from": "b_00000001", "step": "oak"}"#,
        ]
        .map(|value| registry.check_field_value(route, &Json::parse(value).unwrap()));

        assert_eq!(
            routes,
            [
                Ok(()),
                Err(ValueError::new(ValueFault::NamesNoTree("tree".into())).within("step")),
            ]
        );
    }

    #[test]
    fn a_serial_field_holds_only_a_serial() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "task", "scope": "product:p", "identity": "keyed", "idPattern": "^t[0-9]$",
                     "life": false, "origins": ["replica"],
                     "fields": {"number": {"kind": "serial", "writer": "server", "serialNext": []}}}
                ]
            }"#,
        )
        .unwrap();
        let registry = Registry::load(&document).unwrap();
        let number = registry.type_decl("task").unwrap().field("number").unwrap();

        let checks = [b"7".as_slice(), b"0", b"\"seven\""]
            .map(|value| registry.check_field_value(number, &Json::parse(value).unwrap()));

        assert_eq!(
            checks,
            [
                Ok(()),
                Err(ValueError::new(ValueFault::NotASerial("a number"))),
                Err(ValueError::new(ValueFault::NotASerial("a string"))),
            ]
        );
    }

    #[test]
    fn a_registry_checks_ids_and_values_of_its_declarations_whichever_load_made_them_and_no_other_registrys()
     {
        let document = r#"{
            "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
            "types": [
                {"type": "task", "scope": "product:p", "identity": "keyed", "idPattern": "^t[0-9]$",
                 "life": false, "origins": ["replica"], "fields": {"title": {"kind": "lww", "writer": "client"}}}
            ]
        }"#;
        let next_version = document.replacen(r#""version": 1"#, r#""version": 2"#, 1);
        let registry = Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap();
        let second_load = Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap();
        let other_registry =
            Registry::load(&Json::parse(next_version.as_bytes()).unwrap()).unwrap();
        let tasks = [&registry, &second_load, &other_registry]
            .map(|loaded| loaded.type_decl("task").unwrap());

        let id = Json::String("t1".into());
        let title = Json::String("Big task".into());
        let ids = tasks.map(|task| registry.check_id(task, &id));
        let values =
            tasks.map(|task| registry.check_field_value(task.field("title").unwrap(), &title));

        let foreign_type =
            ForeignDeclaration::new("task", registry.fingerprint(), other_registry.fingerprint());
        let foreign_field = ForeignDeclaration::new(
            "title",
            registry.fingerprint(),
            other_registry.fingerprint(),
        );
        let foreign_type = ValueError::new(ValueFault::ForeignType(Box::new(foreign_type)));
        let foreign_field = ValueError::new(ValueFault::ForeignField(Box::new(foreign_field)));
        assert_eq!(ids, [Ok(()), Ok(()), Err(foreign_type)]);
        assert_eq!(values, [Ok(()), Ok(()), Err(foreign_field)]);
    }
}
