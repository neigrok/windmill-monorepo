use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::declarations::commands::{CommandDecl, EngineCommand};
use crate::declarations::fields::FieldDecl;
use crate::declarations::leaves::{Leaf, LeafCompiler};
use crate::declarations::names::{Name, Names};
use crate::declarations::products::ProductDecl;
use crate::declarations::reader::Members;
use crate::declarations::types::{ScopeKind, TypeDecl};
use crate::digest::RegistryFingerprint;
use crate::errors::{ForeignDeclaration, RefFieldError, RegistryError, Violation};
use crate::id::{CommandId, ProductId, TypeId};
use crate::jcs::Canonical;
use crate::json::{Json, Object, ObjectBuilder};

// A deployment's registry, loaded once: every name interned, every declaration typed and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Registry {
    fingerprint: RegistryFingerprint,
    name: Box<str>,
    version: u64,
    min_version: u64,
    products: Box<[ProductDecl]>,
    types: Box<[Arc<TypeDecl>]>,
    commands: Box<[CommandDecl]>,
    governor: Option<TypeId>,
    opener: Option<FieldDecl>,
    before_pull: HashMap<ScopeKind, Box<[CommandId]>>,
}

impl Registry {
    const MEMBERS: &[&str] = &[
        "$schema",
        "registry",
        "version",
        "minVersion",
        "products",
        "types",
        "commands",
    ];
    pub const HELLO_COMPOSITION_SCHEMA: u64 = 17;

    pub fn load(document: &Json) -> Result<Self, RegistryError> {
        let members = Members::new(document, "registry", Self::MEMBERS)?;
        let name = members.name("registry", Name::Registry)?;
        let Some(version) = members.count("version", 1)? else {
            return Err(RegistryError::new(
                name,
                Violation::MissingMember("version".into()),
            ));
        };
        let Some(min_version) = members.count("minVersion", 1)? else {
            return Err(RegistryError::new(
                name,
                Violation::MissingMember("minVersion".into()),
            ));
        };
        if min_version > version {
            let violation = Violation::MinAboveVersion {
                min_version,
                version,
            };
            return Err(RegistryError::new(name, violation));
        }

        let Some(product_documents) = members.declarations("products", Name::Product)? else {
            return Err(RegistryError::new(
                name,
                Violation::MissingMember("products".into()),
            ));
        };
        let Some(type_list) = members.array("types")? else {
            return Err(RegistryError::new(
                name,
                Violation::MissingMember("types".into()),
            ));
        };
        let Some(command_list) = members.array("commands")? else {
            return Err(RegistryError::new(
                name,
                Violation::MissingMember("commands".into()),
            ));
        };
        let type_documents = Registry::by_name(type_list, "type", Name::Member, "types")?;
        let command_documents = Registry::by_name(command_list, "name", Name::Command, "commands")?;

        // The document as the engine reads it: no `$schema`, products, types and commands each by name, as ids are given.
        let by_name = |documents: &BTreeMap<&str, &Json>| -> Json {
            let named =
                documents.iter().map(|(name, document)| ((*name).into(), (*document).clone()));
            Json::Object(Object::new(named.collect()))
        };
        let read = ObjectBuilder::new()
            .str("registry", name)
            .count("version", version)
            .count("minVersion", min_version)
            .json("products", by_name(&product_documents))
            .json("types", by_name(&type_documents))
            .json("commands", by_name(&command_documents))
            .object();
        let fingerprint = RegistryFingerprint::new(&Canonical::new(&read));

        let names = Names::new(&product_documents, &type_documents, &command_documents)?;

        let mut products = Vec::with_capacity(product_documents.len());
        for (product, product_document) in &product_documents {
            products.push(ProductDecl::new(product, product_document, &names)?);
        }

        let mut types = Vec::with_capacity(type_documents.len());
        let mut first_field = 0;
        for type_document in type_documents.values() {
            let declared = TypeDecl::new(type_document, fingerprint, &names, first_field)?;
            first_field += declared.fields().len();
            types.push(declared);
        }

        let mut commands = Vec::with_capacity(command_documents.len());
        for command_document in command_documents.values() {
            commands.push(CommandDecl::new(command_document, &names)?);
        }

        let governor = Registry::check_types(&types)?;
        Registry::check_commands(&commands, &types)?;
        Registry::check_codes(&products)?;
        let opener = Registry::find_opener(&types)?.cloned();

        let compiler = LeafCompiler::new(&names, &types, governor);
        let mut type_leaves: BTreeMap<TypeId, Vec<Leaf>> = BTreeMap::new();
        for declared in &types {
            let leaves = compiler.type_leaves(declared, type_documents[declared.name()])?;
            type_leaves.insert(declared.id(), leaves);
        }

        let mut compiled_commands = Vec::with_capacity(commands.len());
        for declared in commands {
            let leaves = compiler.command_leaves(&declared, command_documents[declared.name()])?;
            compiled_commands.push(declared.with_leaves(leaves));
        }

        let mut compiled_types = Vec::with_capacity(types.len());
        for declared in types {
            let leaves = type_leaves.remove(&declared.id()).unwrap_or_default();
            compiled_types.push(Arc::new(declared.with_leaves(leaves)));
        }

        let mut before_pull: HashMap<ScopeKind, Vec<CommandId>> = HashMap::new();
        for command in compiled_commands.iter().filter(|command| command.before_pull()) {
            before_pull.entry(command.scope()).or_default().push(command.id());
        }

        let registry = Self {
            fingerprint,
            name: name.into(),
            version,
            min_version,
            products: products.into_boxed_slice(),
            types: compiled_types.into_boxed_slice(),
            commands: compiled_commands.into_boxed_slice(),
            governor,
            opener,
            before_pull: before_pull
                .into_iter()
                .map(|(scope, commands)| (scope, commands.into_boxed_slice()))
                .collect(),
        };
        registry.check_defaults()?;

        Ok(registry)
    }

    // The documents of one list by name. A name declared twice is ambiguous, never the later one.
    pub fn by_name<'a>(
        documents: &'a [Json],
        key: &str,
        grammar: Name,
        list: &'static str,
    ) -> Result<BTreeMap<&'a str, &'a Json>, RegistryError> {
        let mut named = BTreeMap::new();
        for (index, document) in documents.iter().enumerate() {
            let place = format!("{list}[{index}]");
            let Some(name) = document.get(key).and_then(Json::as_str) else {
                return Err(RegistryError::new(
                    &place,
                    Violation::MissingMember(key.into()),
                ));
            };
            if !grammar.admits(name) {
                return Err(RegistryError::new(&place, grammar.refusal(name)));
            }
            if named.insert(name, document).is_some() {
                return Err(RegistryError::new(
                    list,
                    Violation::DeclaredTwice(name.into()),
                ));
            }
        }

        Ok(named)
    }

    // Across types: one governing type, one headline per product, keys that never lead home. Answers the governor.
    pub fn check_types(types: &[TypeDecl]) -> Result<Option<TypeId>, RegistryError> {
        let governors: Vec<&TypeDecl> =
            types.iter().filter(|declared| declared.governs()).collect();
        if let [first, second, ..] = governors.as_slice() {
            let violation = Violation::TwoGoverningTypes(first.name().into(), second.name().into());
            return Err(RegistryError::new("types", violation));
        }

        let mut headlines: HashMap<ScopeKind, &str> = HashMap::new();
        for declared in types.iter().filter(|declared| declared.headline()) {
            if let Some(first) = headlines.insert(declared.scope(), declared.name()) {
                let violation = Violation::TwoHeadlines(first.into(), declared.name().into());
                return Err(RegistryError::new("types", violation));
            }
        }

        for declared in types {
            let mut reached_from: BTreeMap<TypeId, TypeId> = BTreeMap::new();
            let mut unvisited: Vec<(TypeId, TypeId)> = declared
                .identity()
                .key_targets()
                .into_iter()
                .map(|target| (declared.id(), target))
                .collect();
            while let Some((from, target)) = unvisited.pop() {
                if target == declared.id() {
                    let mut cycle = vec![declared.name().into()];
                    let mut at = Some(from);
                    while let Some(step) = at.filter(|&step| step != declared.id()) {
                        cycle.push(Box::from(types[step.index()].name()));
                        at = reached_from.get(&step).copied();
                    }
                    cycle.push(declared.name().into());
                    cycle.reverse();

                    let place = format!("types.{}.key", declared.name());
                    let violation = Violation::KeyCycle(cycle.into_boxed_slice());
                    return Err(RegistryError::new(&place, violation));
                }
                if reached_from.contains_key(&target) {
                    continue;
                }

                reached_from.insert(target, from);
                let next = types[target.index()].identity().key_targets();
                unvisited.extend(next.into_iter().map(|next| (target, next)));
            }
        }

        Ok(governors.first().map(|governor| governor.id()))
    }

    // A restore restores non-governing types of its own scope, and no command writes a wholePut type.
    pub fn check_commands(
        commands: &[CommandDecl],
        types: &[TypeDecl],
    ) -> Result<(), RegistryError> {
        for command in commands {
            let place = format!("commands.{}", command.name());
            let restore = command.engine() == Some(EngineCommand::Restore);

            for predicted in command.predicts().iter().map(|predicted| &types[predicted.index()]) {
                if restore && predicted.scope() != command.scope() {
                    let violation = Violation::RestoreElsewhere(predicted.name().into());
                    return Err(RegistryError::new(&place, violation));
                }
                if restore && predicted.governs() {
                    let violation = Violation::RestoreGoverning(predicted.name().into());
                    return Err(RegistryError::new(&place, violation));
                }
                if predicted.whole_put() {
                    let violation = Violation::PredictsWholePut(predicted.name().into());
                    return Err(RegistryError::new(&place, violation));
                }
            }
        }

        Ok(())
    }

    // A product code is the product's own: never declared twice across the registry's products.
    pub fn check_codes(products: &[ProductDecl]) -> Result<(), RegistryError> {
        let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
        for product in products {
            for code in product.codes() {
                let Some(first) = owners.insert(code, product.name().as_str()) else {
                    continue;
                };
                let violation = Violation::CodeTwice {
                    code: code.clone(),
                    first: first.into(),
                    second: product.name().as_str().into(),
                };
                return Err(RegistryError::new("products", violation));
            }
        }

        Ok(())
    }

    // D-4: the one field whose values open a tree to every reader, if the registry declares it.
    pub fn find_opener(types: &[TypeDecl]) -> Result<Option<&FieldDecl>, RegistryError> {
        let openers: Vec<&FieldDecl> = types
            .iter()
            .flat_map(TypeDecl::fields)
            .filter(|field| field.opens().is_some())
            .collect();

        match openers.as_slice() {
            [] => Ok(None),
            [opener] => Ok(Some(opener)),
            [first, second, ..] => {
                let first_owner = types[first.owner().index()].name();
                let second_owner = types[second.owner().index()].name();
                let violation = Violation::TwoOpeningFields(
                    format!("{first_owner}.{}", first.name()).into(),
                    format!("{second_owner}.{}", second.name()).into(),
                );
                Err(RegistryError::new("types", violation))
            }
        }
    }

    pub fn check_defaults(&self) -> Result<(), RegistryError> {
        for declared in &self.types {
            for field in declared.fields() {
                let Some(default) = field.default() else {
                    continue;
                };

                let place = format!("types.{}.{}", declared.name(), field.name());
                self.check_field_value(field, default).map_err(|error| {
                    RegistryError::new(&place, Violation::DefaultOffDomain(error))
                })?;
            }
        }

        Ok(())
    }

    pub fn fingerprint(&self) -> RegistryFingerprint {
        self.fingerprint
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn min_version(&self) -> u64 {
        self.min_version
    }

    pub fn products(&self) -> &[ProductDecl] {
        &self.products
    }

    pub fn product_id(&self, name: &str) -> Option<ProductId> {
        let index =
            self.products.binary_search_by(|product| product.name().as_str().cmp(name)).ok()?;
        Some(self.products[index].id())
    }

    pub fn product(&self, id: ProductId) -> &ProductDecl {
        &self.products[id.index()]
    }

    pub fn types(&self) -> &[Arc<TypeDecl>] {
        &self.types
    }

    pub fn type_id(&self, name: &str) -> Option<TypeId> {
        self.type_decl(name).map(|declared| declared.id())
    }

    pub fn type_decl(&self, name: &str) -> Option<&Arc<TypeDecl>> {
        let index = self.types.binary_search_by(|declared| declared.name().cmp(name)).ok()?;
        self.types.get(index)
    }

    // The type of an id this registry issued, as its declarations and the rows read through it hold.
    pub fn type_decl_by_id(&self, id: TypeId) -> &TypeDecl {
        &self.types[id.index()]
    }

    // A declaration of this registry, by this load or another of the same document, passes; another's is named.
    pub fn check_declared(&self, declared: &TypeDecl) -> Result<(), ForeignDeclaration> {
        if declared.registry_fingerprint() == self.fingerprint {
            return Ok(());
        }

        Err(ForeignDeclaration::new(
            declared.name(),
            self.fingerprint,
            declared.registry_fingerprint(),
        ))
    }

    // The declaration that declares the field, when the field is this registry's.
    pub fn owner(&self, field: &FieldDecl) -> Option<&Arc<TypeDecl>> {
        if field.registry_fingerprint() != self.fingerprint {
            return None;
        }

        self.types.get(field.owner().index())
    }

    pub fn commands(&self) -> &[CommandDecl] {
        &self.commands
    }

    pub fn command_id(&self, name: &str) -> Option<CommandId> {
        let index = self.commands.binary_search_by(|command| command.name().cmp(name)).ok()?;
        Some(self.commands[index].id())
    }

    pub fn command(&self, id: CommandId) -> &CommandDecl {
        &self.commands[id.index()]
    }

    pub fn governor(&self) -> Option<TypeId> {
        self.governor
    }

    // The one field whose values open a tree, if the registry declares it.
    pub fn opener(&self) -> Option<&FieldDecl> {
        self.opener.as_ref()
    }

    // The product's primary types, a visible record of any of which holds records.
    pub fn primary_types(&self, product: ProductId) -> Vec<&TypeDecl> {
        let declared =
            self.types.iter().filter(|declared| declared.scope() == ScopeKind::Product(product));
        declared.filter(|declared| declared.primary()).map(Arc::as_ref).collect()
    }

    // The product's one headline type, whose visible records a hello tallies.
    pub fn headline_type(&self, product: ProductId) -> Option<&TypeDecl> {
        let declared =
            self.types.iter().filter(|declared| declared.scope() == ScopeKind::Product(product));
        declared.filter(|declared| declared.headline()).map(Arc::as_ref).next()
    }

    // The server-internal commands that run before every pull of a scope of this kind.
    pub fn before_pull(&self, scope: ScopeKind) -> &[CommandId] {
        self.before_pull.get(&scope).map_or(&[], |commands| commands)
    }

    // R-9: a hello names the composition it serves from this registry version on.
    pub fn hello_names_composition(&self) -> bool {
        self.version >= Self::HELLO_COMPOSITION_SCHEMA
    }
}

// A field of a registry's that its type's rows are found by: a `ref` that is no parent, on a field that holds ids.
pub struct FindableRef<'r> {
    type_decl: &'r TypeDecl,
    field: &'r FieldDecl,
    target: &'r TypeDecl,
}

impl<'r> FindableRef<'r> {
    pub fn new(registry: &'r Registry, field: &'r FieldDecl) -> Result<Self, RefFieldError> {
        let Some(type_decl) = registry.owner(field) else {
            let foreign = ForeignDeclaration::new(
                field.name(),
                registry.fingerprint(),
                field.registry_fingerprint(),
            );
            return Err(RefFieldError::Foreign(Box::new(foreign)));
        };
        if field.parent() {
            return Err(RefFieldError::Parent {
                type_name: type_decl.name().into(),
                field: field.name().into(),
            });
        }
        let Some(target) = field.target() else {
            return Err(RefFieldError::Undeclared {
                type_name: type_decl.name().into(),
                field: field.name().into(),
            });
        };
        if !field.kind().holds_ids() {
            return Err(RefFieldError::Kind {
                type_name: type_decl.name().into(),
                field: field.name().into(),
                kind: field.kind().name(),
            });
        }

        Ok(Self {
            type_decl,
            field,
            target: registry.type_decl_by_id(target),
        })
    }

    pub fn type_decl(&self) -> &'r TypeDecl {
        self.type_decl
    }

    pub fn field(&self) -> &'r FieldDecl {
        self.field
    }

    // The type whose ids the field holds.
    pub fn target(&self) -> &'r TypeDecl {
        self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::FieldId;

    #[test]
    fn a_registry_interns_products_types_fields_and_commands_in_name_order() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 2, "minVersion": 1, "products": {"q": {}, "p": {}},
                "types": [
                    {"type": "card", "scope": "product:p", "identity": "keyed", "idPattern": "^c[0-9]$",
                     "life": false, "origins": ["replica"],
                     "fields": {"title": {"kind": "lww", "writer": "client"}, "body": {"kind": "lww", "writer": "client"}}},
                    {"type": "board", "scope": "product:p", "identity": "keyed", "idPattern": "^b[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {"title": {"kind": "lww", "writer": "client"}}}
                ],
                "commands": [
                    {"name": "p.rename", "scope": "product:p", "origins": ["replica"], "serverInternal": false, "args": {}},
                    {"name": "p.archive", "scope": "product:p", "origins": ["replica"], "serverInternal": false, "args": {}}
                ]
            }"#,
        )
        .unwrap();

        let registry = Registry::load(&document).unwrap();
        let card = registry.type_decl("card").unwrap();

        let type_ids = [
            registry.type_id("board"),
            registry.type_id("card"),
            registry.type_id("lane"),
        ];
        assert_eq!(type_ids, [Some(TypeId::new(0)), Some(TypeId::new(1)), None]);

        let field_ids = [
            card.field("body").map(FieldDecl::id),
            card.field("title").map(FieldDecl::id),
            card.field("size").map(FieldDecl::id),
        ];
        let field_names: Vec<&str> = registry
            .types()
            .iter()
            .flat_map(|declared| declared.fields())
            .map(FieldDecl::name)
            .collect();
        assert_eq!(
            field_ids,
            [Some(FieldId::new(1)), Some(FieldId::new(2)), None]
        );
        assert_eq!(field_names, ["title", "body", "title"]);

        let command_ids = [
            registry.command_id("p.archive"),
            registry.command_id("p.rename"),
        ];
        assert_eq!(
            command_ids,
            [Some(CommandId::new(0)), Some(CommandId::new(1))]
        );

        let products = ["p", "q"].map(|name| {
            let id = registry.product_id(name).unwrap();
            (id, registry.product(id).name().as_str())
        });
        assert_eq!(
            products,
            [(ProductId::new(0), "p"), (ProductId::new(1), "q")]
        );
    }

    #[test]
    fn an_ambiguous_registry_is_refused_naming_the_ambiguity() {
        let two_governors = Json::parse(
            br#"{
                "registry": "mini", "version": 2, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "folder", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^f_[0-9a-f]{8}$", "mint": {"prefix": "f_", "alphabet": "0123456789abcdef", "length": 8},
                     "life": true, "revivable": false, "deadRows": "keep", "governs": "tree", "origins": ["replica"], "fields": {}},
                    {"type": "board", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^b_[0-9a-f]{8}$", "mint": {"prefix": "b_", "alphabet": "0123456789abcdef", "length": 8},
                     "life": true, "revivable": false, "deadRows": "keep", "governs": "tree", "origins": ["replica"], "fields": {}}
                ]
            }"#,
        )
        .unwrap();
        let declared_twice = Json::parse(
            br#"{
                "registry": "mini", "version": 2, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "board", "scope": "product:p", "identity": "keyed", "idPattern": "^b[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {}},
                    {"type": "board", "scope": "product:p", "identity": "keyed", "idPattern": "^c[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {}}
                ]
            }"#,
        )
        .unwrap();
        let key_cycle = Json::parse(
            br#"{
                "registry": "mini", "version": 2, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "card", "scope": "product:p", "identity": "keyed", "key": {"ref": "lane"},
                     "life": false, "origins": ["replica"], "fields": {}},
                    {"type": "lane", "scope": "product:p", "identity": "keyed", "key": {"ref": "card"},
                     "life": false, "origins": ["replica"], "fields": {}}
                ]
            }"#,
        )
        .unwrap();

        let refusals = [
            Registry::load(&two_governors).err(),
            Registry::load(&declared_twice).err(),
            Registry::load(&key_cycle).err(),
        ];
        let messages = refusals.iter().flatten().map(ToString::to_string).collect::<Vec<_>>();

        assert_eq!(
            refusals,
            [
                Some(RegistryError::new(
                    "types",
                    Violation::TwoGoverningTypes("board".into(), "folder".into())
                )),
                Some(RegistryError::new(
                    "types",
                    Violation::DeclaredTwice("board".into())
                )),
                Some(RegistryError::new(
                    "types.card.key",
                    Violation::KeyCycle(Box::new(["card".into(), "lane".into(), "card".into()]))
                )),
            ]
        );
        assert_eq!(
            messages,
            [
                "types: board and folder both govern trees, so which one a tree belongs to is ambiguous",
                "types: board is declared twice, which makes it ambiguous",
                "types.card.key: the keys lead around card -> lane -> card",
            ]
        );
    }

    #[test]
    fn an_id_domain_on_a_minted_or_singleton_identity_is_refused_naming_that_identity() {
        let registry = |identity: &str| {
            let text = format!(
                r#"{{
                    "registry": "mini", "version": 1, "minVersion": 1, "products": {{"p": {{}}}}, "commands": [],
                    "types": [
                        {{"type": "item", "scope": "product:p", "identity": "{identity}",
                         "idDomain": {{"type": "string", "unit": "chars", "min": 1, "max": 8}}, "life": false, "origins": ["replica"], "fields": {{}}}}
                    ]
                }}"#
            );
            Json::parse(text.as_bytes()).unwrap()
        };

        let messages = ["minted", "singleton"].map(|identity| {
            Registry::load(&registry(identity)).err().map(|error| error.to_string())
        });

        assert_eq!(
            messages,
            [
                Some("types.item: idDomain is for derived and keyed ids, not minted".to_string()),
                Some(
                    "types.item: idDomain is for derived and keyed ids, not singleton".to_string()
                ),
            ]
        );
    }

    #[test]
    fn a_ref_path_leaving_its_domain_is_refused_naming_the_path_up_to_where_it_left() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}},
                "types": [
                    {"type": "item", "scope": "product:p", "identity": "keyed", "idPattern": "^i[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {}}
                ],
                "commands": [
                    {"name": "p.move", "scope": "product:p", "origins": ["replica"], "serverInternal": false,
                     "args": {"input": {"type": "json", "domain": {"type": "object",
                                        "properties": {"from": {"type": "string"}}}}},
                     "refPaths": [{"path": ["input", "from", "id"], "type": "item",
                                   "scope": {"kind": "fixed", "value": "self/p"}}]}
                ]
            }"#,
        )
        .unwrap();

        let refused = Registry::load(&document).err().map(|error| error.to_string());

        assert_eq!(
            refused,
            Some(
                "commands.p.move.refPaths.input.from.id: the path input.from.id runs outside the declared objects"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_refusal_code_two_products_declare_is_refused_naming_both() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "types": [], "commands": [],
                "products": {"p": {"codes": ["too-heavy", "too-light"]}, "q": {"codes": ["too-light"]}}
            }"#,
        )
        .unwrap();

        let refused = Registry::load(&document).err().map(|error| error.to_string());

        assert_eq!(
            refused,
            Some(
                "products: p and q both declare the code too-light, so its product is ambiguous"
                    .to_string()
            )
        );
    }

    #[test]
    fn an_inverse_command_whose_input_is_no_json_is_refused_naming_its_kind() {
        let registry = |kind: &str| {
            let text = format!(
                r#"{{
                    "registry": "mini", "version": 1, "minVersion": 1, "products": {{"p": {{}}}},
                    "types": [
                        {{"type": "item", "scope": "product:p", "identity": "keyed", "idPattern": "^i[0-9]$",
                         "life": false, "origins": ["replica"], "fields": {{}}}}
                    ],
                    "commands": [
                        {{"name": "p.undo", "scope": "product:p", "origins": ["replica"], "serverInternal": false,
                         "scopedEffects": true, "inverse": true, "args": {{"input": {{"type": "{kind}"}}}}}}
                    ]
                }}"#
            );
            Json::parse(text.as_bytes()).unwrap()
        };

        let refusals = ["time", "ref<item>"]
            .map(|kind| Registry::load(&registry(kind)).err().map(|error| error.to_string()));

        assert_eq!(
            refusals,
            [
                Some("commands.p.undo: an inverse command's input is json, not time".to_string()),
                Some("commands.p.undo: an inverse command's input is json, not a ref".to_string()),
            ]
        );
    }

    #[test]
    fn a_field_both_declared_and_retired_is_refused_naming_it() {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "card", "scope": "product:p", "identity": "keyed", "idPattern": "^c[0-9]$",
                     "life": false, "origins": ["replica"], "retired": ["colour", "title"],
                     "fields": {"title": {"kind": "lww", "writer": "client"}}}
                ]
            }"#,
        )
        .unwrap();

        let refused = Registry::load(&document).err().map(|error| error.to_string());

        assert_eq!(
            refused,
            Some("types.card: title is both declared and retired".to_string())
        );
    }

    #[test]
    fn a_default_off_its_field_or_a_register_whose_blank_value_forgets_is_refused_naming_it() {
        let registry = |fields: &str| {
            let document = format!(
                r#"{{
                    "registry": "mini", "version": 1, "minVersion": 1, "products": {{"p": {{}}}}, "commands": [],
                    "types": [
                        {{"type": "card", "scope": "product:p", "identity": "keyed", "idPattern": "^c[0-9]$",
                         "life": false, "origins": ["replica"], "fields": {fields}}}
                    ]
                }}"#
            );
            Json::parse(document.as_bytes()).unwrap()
        };
        let on_text = registry(
            r#"{"notes": {"kind": "text", "writer": "client", "unit": "bytes", "max": 100, "default": "Big task"}}"#,
        );
        let off_domain = registry(
            r#"{"size": {"kind": "lww", "writer": "client", "domain": {"type": "number", "max": 10}, "default": 20}}"#,
        );
        let forgets =
            registry(r#"{"title": {"kind": "lww", "writer": "client", "blankForgets": true}}"#);

        let refused = [on_text, off_domain, forgets]
            .map(|document| Registry::load(&document).err().map(|error| error.to_string()));

        assert_eq!(
            refused,
            [
                Some(
                    "types.card.notes: a default is for a lattice field, not a text one"
                        .to_string()
                ),
                Some(
                    "types.card.size: the default is off the field's domain: 20 is above 10"
                        .to_string()
                ),
                Some(
                    "types.card.title: only a blank text forgets, not a field of the kind lww"
                        .to_string()
                )
            ]
        );
    }

    #[test]
    fn a_mint_drawing_off_its_pattern_or_a_whole_put_unkeyed_or_merging_is_refused_naming_it() {
        let registry = |task: &str| {
            let document = format!(
                r#"{{
                    "registry": "mini", "version": 1, "minVersion": 1, "products": {{"p": {{}}}}, "commands": [],
                    "types": [{{"type": "task", "scope": "product:p", "life": true, "revivable": false,
                        "deadRows": "spent", "origins": ["replica"], {task}}}]
                }}"#
            );
            Json::parse(document.as_bytes()).unwrap()
        };
        let minted =
            r#""identity": "minted", "idSpace": "global", "idPattern": "^[a-z]{8}$", "fields": {}"#;
        let off_pattern = registry(&format!(
            r#"{minted}, "mint": {{"prefix": "", "alphabet": "abcX", "length": 8}}"#
        ));
        let minted_whole_put = registry(&format!(
            r#"{minted}, "mint": {{"prefix": "", "alphabet": "abc", "length": 8}}, "wholePut": true"#
        ));
        let merging_whole_put = registry(
            r#""identity": "keyed", "idPattern": "^[a-z]{8}$", "wholePut": true,
                "fields": {"claim": {"kind": "fww", "writer": "client", "domain": {"type": "string"}}}"#,
        );

        let refused = [off_pattern, minted_whole_put, merging_whole_put]
            .map(|document| Registry::load(&document).err().map(|error| error.to_string()));

        assert_eq!(
            refused,
            [
                Some("types.task.mint: an id drawn from 'X' does not match ^[a-z]{8}$".to_string()),
                Some("types.task: wholePut is for keyed types, not minted ones".to_string()),
                Some(
                    "types.task: a wholePut type's client fields are lww, but claim is not"
                        .to_string()
                )
            ]
        );
    }

    #[test]
    fn an_unknown_identity_or_kind_is_refused_as_unknown_before_the_rules_that_read_it() {
        let unknown_identity = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "item", "scope": "product:p", "identity": "mintd", "idSpace": "scope",
                     "idPattern": "^i_[a-z]{4}$", "mint": {"prefix": "i_", "alphabet": "ab", "length": 4},
                     "life": true, "revivable": false, "deadRows": "keep", "origins": ["replica"], "fields": {}}
                ]
            }"#,
        )
        .unwrap();
        let unknown_kind = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "item", "scope": "product:p", "identity": "keyed", "idPattern": "^i$",
                     "life": false, "origins": ["replica"],
                     "fields": {"number": {"kind": "serail", "writer": "server", "serialNext": []}}}
                ]
            }"#,
        )
        .unwrap();

        let messages = [
            Registry::load(&unknown_identity).err().map(|error| error.to_string()),
            Registry::load(&unknown_kind).err().map(|error| error.to_string()),
        ];

        assert_eq!(
            messages,
            [
                Some(
                    "types.item.identity: \"mintd\" is not minted, derived, keyed or singleton"
                        .to_string()
                ),
                Some(
                    "types.item.number.kind: \"serail\" is not lww, ranked, fww, const, time, serial or text"
                        .to_string()
                ),
            ]
        );
    }

    #[test]
    fn a_member_its_identity_or_kind_ignores_is_still_read_for_its_shape() {
        let bad_seeded = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "item", "scope": "product:p", "identity": "keyed", "idPattern": "^i$",
                     "seeded": {"seedMax": 0, "ordinalMax": 0},
                     "life": false, "origins": ["replica"], "fields": {}}
                ]
            }"#,
        )
        .unwrap();
        let bad_rank = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "item", "scope": "product:p", "identity": "keyed", "idPattern": "^i$",
                     "life": false, "origins": ["replica"],
                     "fields": {"title": {"kind": "lww", "writer": "client", "rank": "x"}}}
                ]
            }"#,
        )
        .unwrap();
        let well_shaped = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "item", "scope": "product:p", "identity": "keyed", "idPattern": "^i$",
                     "seeded": {"seedMax": 8, "ordinalMax": 100}, "derive": {"fallback": "item"},
                     "life": false, "origins": ["replica"],
                     "fields": {"title": {"kind": "lww", "writer": "client", "rank": {"low": 1}}}}
                ]
            }"#,
        )
        .unwrap();

        let messages = [
            Registry::load(&bad_seeded).err().map(|error| error.to_string()),
            Registry::load(&bad_rank).err().map(|error| error.to_string()),
            Registry::load(&well_shaped).err().map(|error| error.to_string()),
        ];

        assert_eq!(
            messages,
            [
                Some(
                    "types.item.seeded.seedMax: 0 is not an integer from 1 to 9007199254740991"
                        .to_string()
                ),
                Some("types.item.title.rank: expected an object, found a string".to_string()),
                None,
            ]
        );
    }

    #[test]
    fn a_registry_is_fingerprinted_as_the_engine_reads_it_so_only_an_edit_it_reads_is_another_registry()
     {
        let task = r#"{"type": "task", "scope": "product:p", "identity": "keyed", "idPattern": "^t[0-9]$",
            "life": false, "origins": ["replica"], "fields": {"title": {"kind": "lww", "writer": "client"}}}"#;
        let pin = r#"{"type": "pin", "scope": "product:p", "identity": "keyed", "idPattern": "^p[0-9]$",
            "life": false, "origins": ["replica"], "fields": {"done": {"kind": "lww", "writer": "client"}}}"#;
        let respelled_task = r#"{ "fields": {"title": {"writer": "client", "kind": "lww"}}, "origins": ["replica"],
            "life": false, "idPattern": "^t[0-9]$", "identity": "keyed", "scope": "product:p", "type": "\u0074ask" }"#;
        let renamed_pin = pin.replacen(r#""type": "pin""#, r#""type": "zap""#, 1);

        let document = |types: &str| {
            format!(
                r#"{{"registry": "mini", "version": 2, "minVersion": 1, "products": {{"p": {{}}}}, "commands": [],
                "types": [{types}]}}"#
            )
        };
        let original = document(&format!("{task}, {pin}"));
        let reordered = document(&format!("{pin}, {task}"));
        let schema_named = original.replacen('{', r#"{"$schema": "./registry.schema.json", "#, 1);
        let respelled = document(&format!("{respelled_task}, {pin}")).replacen(
            r#""version": 2"#,
            r#""version": 2e0"#,
            1,
        );
        let renamed = document(&format!("{task}, {renamed_pin}"));
        let min_raised = original.replacen(r#""minVersion": 1"#, r#""minVersion": 2"#, 1);

        let loaded = [
            original,
            reordered,
            schema_named,
            respelled,
            renamed,
            min_raised,
        ]
        .map(|text| Registry::load(&Json::parse(text.as_bytes()).unwrap()).unwrap());
        let read = |registry: &Registry| -> Vec<String> {
            let mut read = Vec::new();
            for declared in registry.types() {
                for field in declared.fields() {
                    let type_id = declared.id();
                    let field_id = field.id();
                    let name = declared.name();
                    read.push(format!("{name} {type_id:?} {} {field_id:?}", field.name()));
                }
            }
            read
        };

        let alike = [
            "pin TypeId(0) done FieldId(0)",
            "task TypeId(1) title FieldId(1)",
        ];
        let renamed_read = [
            "task TypeId(0) title FieldId(0)",
            "zap TypeId(1) done FieldId(1)",
        ];
        assert_eq!(
            loaded.each_ref().map(read),
            [alike, alike, alike, alike, renamed_read, alike]
                .map(|read| read.map(String::from).to_vec())
        );

        let original = loaded[0].fingerprint();
        let fingerprints = loaded.each_ref().map(Registry::fingerprint);
        assert_eq!(fingerprints[..4], [original; 4]);
        assert_ne!(fingerprints[4], original);
        assert_ne!(fingerprints[5], original);
    }
}
