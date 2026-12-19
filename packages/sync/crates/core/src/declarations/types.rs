use crate::declarations::domain::Shape;
use crate::declarations::fields::{FieldDecl, FieldKind, Writer};
use crate::declarations::identity::{IdSpace, Identity, IdentityKind};
use crate::declarations::leaves::Leaf;
use crate::declarations::names::{FieldNames, Name, Names};
use crate::declarations::reader::Members;
use crate::digest::RegistryFingerprint;
use crate::errors::{ForeignField, IdError, RecordError, RecordFault, RegistryError, Violation};
use crate::id::{FieldId, ProductId, ScopePlace, SeededId, TypeId};
use crate::json::Json;

// One record type of one registry: where its records live, how their ids are made and checked, and its fields.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeDecl {
    registry_fingerprint: RegistryFingerprint,
    id: TypeId,
    name: Box<str>,
    scope: ScopeKind,
    identity: Identity,
    life: bool,
    dead_rows: Option<DeadRows>,
    revivable: bool,
    governs: bool,
    origins: Origins,
    fields: Box<[FieldDecl]>,
    retired: Box<[Box<str>]>,
    cap: Option<u64>,
    visible_when: Box<[FieldId]>,
    primary: bool,
    headline: bool,
    whole_put: bool,
    leaves: Box<[Leaf]>,
}

// Where a type's records or a command live: one product's scope, a tree, or an owner's overlay of a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScopeKind {
    Product(ProductId),
    Tree,
    Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origins {
    replica: bool,
    server: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeadRows {
    Keep,
    Spent,
}

// When a record of a type is visible: always, while alive, while one of these fields is set, or while holding any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility<'d> {
    Always,
    WhileAlive,
    WhileSet(&'d [FieldId]),
    WhileHolding,
}

impl TypeDecl {
    const MEMBERS: &[&str] = &[
        "type",
        "scope",
        "identity",
        "idSpace",
        "idPattern",
        "idDomain",
        "key",
        "singletonId",
        "derive",
        "seeded",
        "life",
        "wholePut",
        "revivable",
        "deadRows",
        "governs",
        "origins",
        "fields",
        "retired",
        "cap",
        "visibleWhen",
        "primary",
        "headline",
        "mint",
    ];

    // The type at `document` with its fields, which take the ids from `first_field` on in name order.
    pub(crate) fn new(
        document: &Json,
        registry_fingerprint: RegistryFingerprint,
        names: &Names<'_>,
        first_field: usize,
    ) -> Result<Self, RegistryError> {
        let name = document.get("type").and_then(Json::as_str).unwrap_or_default();
        let members = Members::new(document, &format!("types.{name}"), Self::MEMBERS)?;
        let name = members.name("type", Name::Member)?;
        let id = names.type_id(name, members.place())?;
        let place = members.place().to_owned();

        let identity = Identity::new(&members, names)?;
        let kind = identity.kind();
        let scope = ScopeKind::new(&members, names)?;

        let Some(life) = members.boolean("life")? else {
            return Err(RegistryError::new(
                &place,
                Violation::MissingMember("life".into()),
            ));
        };
        let revivable = members.boolean("revivable")?;
        let dead_rows = DeadRows::new(&members)?;
        let governs = members.string("governs")?;
        if let Some(other) = governs.filter(|governs| *governs != "tree") {
            return Err(RegistryError::new(
                &place,
                Violation::NotOneOf(other.into(), "tree"),
            ));
        }
        let governs = governs.is_some();
        let origins = Origins::new(&members)?;

        let primary = members.truth("primary")?;
        let headline = members.truth("headline")?;
        let whole_put = members.truth("wholePut")?;
        let cap = members.count("cap", 1)?;
        let retired = members.names("retired", Name::Member, 1)?.unwrap_or_default();

        let born = identity.is_born();
        if kind == IdentityKind::Singleton && life {
            return Err(RegistryError::new(&place, Violation::SingletonWithLife));
        }
        if born && !life {
            return Err(RegistryError::new(&place, Violation::BornWithoutLife));
        }
        if born && revivable.is_none() {
            return Err(RegistryError::new(
                &place,
                Violation::MissingMember("revivable".into()),
            ));
        }
        let lives = born || (kind == IdentityKind::Keyed && life);
        if lives && dead_rows.is_none() {
            return Err(RegistryError::new(
                &place,
                Violation::MissingMember("deadRows".into()),
            ));
        }

        let revivable = revivable.unwrap_or(false);
        if revivable && !born {
            return Err(RegistryError::new(&place, Violation::RevivableUnborn));
        }
        if revivable && dead_rows != Some(DeadRows::Keep) {
            return Err(RegistryError::new(&place, Violation::RevivableSpendsRows));
        }

        if governs && scope.product().is_none() {
            return Err(RegistryError::new(
                &place,
                Violation::GoverningOutsideProduct,
            ));
        }
        if governs && kind != IdentityKind::Minted {
            return Err(RegistryError::new(
                &place,
                Violation::GoverningNotMinted(kind.name()),
            ));
        }
        if governs && revivable {
            return Err(RegistryError::new(&place, Violation::GoverningRevivable));
        }
        if governs && identity.space() != IdSpace::Global {
            return Err(RegistryError::new(&place, Violation::GoverningScopedIds));
        }

        if !origins.replica() {
            return Err(RegistryError::new(
                &place,
                Violation::TypeWithoutReplicaOrigin,
            ));
        }
        if headline && !primary {
            return Err(RegistryError::new(&place, Violation::HeadlineNotPrimary));
        }
        if headline && scope.product().is_none() {
            return Err(RegistryError::new(
                &place,
                Violation::HeadlineOutsideProduct,
            ));
        }

        let Some(field_documents) = members.declarations("fields", Name::Member)? else {
            return Err(RegistryError::new(
                &place,
                Violation::MissingMember("fields".into()),
            ));
        };
        let field_names = FieldNames::new(&field_documents, first_field, &place)?;
        let tree_singleton = scope == ScopeKind::Tree && kind == IdentityKind::Singleton;
        let mut fields = Vec::new();
        for (field, field_document) in &field_documents {
            let field_place = format!("{place}.{field}");
            let declared = FieldDecl::new(
                field,
                field_document,
                &field_place,
                registry_fingerprint,
                id,
                names,
                &field_names,
            )?;

            let ordered =
                declared.domain().is_some_and(|domain| matches!(domain.shape(), Shape::FracKey));
            if ordered && !born {
                return Err(RegistryError::new(
                    &field_place,
                    Violation::OrderFieldUnborn,
                ));
            }
            if declared.opens().is_some() && !tree_singleton {
                return Err(RegistryError::new(
                    &field_place,
                    Violation::OpensOutsideTreeSingleton,
                ));
            }
            fields.push(declared);
        }

        if let Some(both) = retired.iter().find(|retired| field_names.contains(retired)) {
            return Err(RegistryError::new(
                &place,
                Violation::DeclaredAndRetired((*both).into()),
            ));
        }

        let visible_when = members.names("visibleWhen", Name::Member, 1)?.unwrap_or_default();
        if !visible_when.is_empty() && life {
            return Err(RegistryError::new(&place, Violation::VisibleWhenWithLife));
        }
        let visible_when = field_names.field_ids(&visible_when, &place)?;

        let parents: Vec<&FieldDecl> = fields.iter().filter(|field| field.parent()).collect();
        if let [first, second, ..] = parents.as_slice() {
            let violation = Violation::TwoParentFields(first.name().into(), second.name().into());
            return Err(RegistryError::new(&place, violation));
        }

        if whole_put {
            TypeDecl::check_whole_put(&identity, life, &fields, &place)?;
        }

        Ok(Self {
            registry_fingerprint,
            id,
            name: name.into(),
            scope,
            identity,
            life,
            dead_rows,
            revivable,
            governs,
            origins,
            fields: fields.into_boxed_slice(),
            retired: retired.into_iter().map(Box::from).collect(),
            cap,
            visible_when,
            primary,
            headline,
            whole_put,
            leaves: Box::new([]),
        })
    }

    // A whole put writes every client field at once: keyed, with life, no text, client lattices lww.
    pub fn check_whole_put(
        identity: &Identity,
        life: bool,
        fields: &[FieldDecl],
        place: &str,
    ) -> Result<(), RegistryError> {
        if identity.kind() != IdentityKind::Keyed {
            return Err(RegistryError::new(
                place,
                Violation::WholePutUnkeyed(identity.name()),
            ));
        }
        if !life {
            return Err(RegistryError::new(place, Violation::WholePutWithoutLife));
        }
        if let Some(text) = fields.iter().find(|field| matches!(field.kind(), FieldKind::Text)) {
            return Err(RegistryError::new(
                place,
                Violation::WholePutText(text.name().into()),
            ));
        }
        let merged = fields.iter().find(|field| {
            let client = field.writer() == Writer::Client;
            client && field.kind().is_lattice() && !matches!(field.kind(), FieldKind::Lww)
        });
        if let Some(merged) = merged {
            let violation = Violation::WholePutMergedField(merged.name().into());
            return Err(RegistryError::new(place, violation));
        }

        Ok(())
    }

    // D-8: `<seed>-<n>`, the seed an id within seedMax, n within ordinalMax, and the whole an id too.
    pub fn seeded_id(&self, seed: &str, ordinal: u64) -> Result<SeededId, IdError> {
        let Identity::Minted {
            seed_rule: Some(seed_rule),
            pattern,
            ..
        } = &self.identity
        else {
            return Err(IdError::NotSeeded(self.name.clone()));
        };

        if !pattern.matches(seed) {
            return Err(IdError::SeedOffPattern {
                seed: seed.into(),
                pattern: pattern.source().into(),
            });
        }
        let seeded = SeededId::new(seed, ordinal, seed_rule)?;
        let id = seeded.to_string();
        if !pattern.matches(&id) {
            return Err(IdError::SeededOffPattern {
                id: id.into(),
                pattern: pattern.source().into(),
            });
        }

        Ok(seeded)
    }

    pub fn with_leaves(self, leaves: Vec<Leaf>) -> Self {
        Self {
            leaves: leaves.into_boxed_slice(),
            ..self
        }
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.registry_fingerprint
    }

    pub fn id(&self) -> TypeId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn scope(&self) -> ScopeKind {
        self.scope
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn life(&self) -> bool {
        self.life
    }

    pub fn dead_rows(&self) -> Option<DeadRows> {
        self.dead_rows
    }

    // Whether a write may bring a dead record back: a keyed one, or one of a type declared revivable.
    pub fn may_return(&self) -> bool {
        let keyed = self.identity.kind() == IdentityKind::Keyed;
        self.life && (keyed || self.revivable)
    }

    pub fn revivable(&self) -> bool {
        self.revivable
    }

    pub fn governs(&self) -> bool {
        self.governs
    }

    pub fn origins(&self) -> Origins {
        self.origins
    }

    pub fn fields(&self) -> &[FieldDecl] {
        &self.fields
    }

    pub fn field(&self, name: &str) -> Option<&FieldDecl> {
        let found = self.fields.binary_search_by(|field| field.name().cmp(name));
        found.ok().map(|index| &self.fields[index])
    }

    // Fields take their ids in name order, so the same list is sorted by id too.
    pub fn field_by_id(&self, id: FieldId) -> Option<&FieldDecl> {
        let found = self.fields.binary_search_by_key(&id, FieldDecl::id);
        found.ok().map(|index| &self.fields[index])
    }

    // The fields step 11 numbers, in id order.
    pub fn serial_fields(&self) -> impl Iterator<Item = &FieldDecl> {
        self.fields.iter().filter(|field| match field.kind() {
            FieldKind::Serial(_) => true,
            FieldKind::Lww
            | FieldKind::Ranked(_)
            | FieldKind::Fww
            | FieldKind::Const
            | FieldKind::Time
            | FieldKind::Text => false,
        })
    }

    // A field of this registry passes, another type's too; one of another registry is refused, naming both.
    pub fn check_registry(&self, field: &FieldDecl) -> Result<(), RecordError> {
        if field.registry_fingerprint() == self.registry_fingerprint {
            return Ok(());
        }

        let foreign = ForeignField::new(
            &self.name,
            self.registry_fingerprint,
            field.name(),
            field.registry_fingerprint(),
        );
        let fault = RecordFault::ForeignField(Box::new(foreign));
        Err(RecordError::new("", fault))
    }

    // A field of this type, in whichever load of this registry, passes; any other is refused, named with this type.
    pub fn check_own(&self, field: &FieldDecl) -> Result<(), RecordError> {
        self.check_registry(field)?;
        if field.owner() == self.id {
            return Ok(());
        }

        let fault = RecordFault::OtherTypeField {
            type_name: self.name.clone(),
            field: field.name().into(),
        };
        Err(RecordError::new("", fault))
    }

    pub fn retired(&self) -> &[Box<str>] {
        &self.retired
    }

    pub fn cap(&self) -> Option<u64> {
        self.cap
    }

    pub fn visibility(&self) -> Visibility<'_> {
        if self.identity.kind() == IdentityKind::Singleton {
            return Visibility::Always;
        }
        if self.life {
            return Visibility::WhileAlive;
        }
        if self.visible_when.is_empty() {
            return Visibility::WhileHolding;
        }

        Visibility::WhileSet(&self.visible_when)
    }

    pub fn primary(&self) -> bool {
        self.primary
    }

    pub fn headline(&self) -> bool {
        self.headline
    }

    pub fn whole_put(&self) -> bool {
        self.whole_put
    }

    // The ref field the registry marks as its parent, one at most.
    pub fn parent(&self) -> Option<&FieldDecl> {
        self.fields.iter().find(|field| field.parent())
    }

    pub fn leaves(&self) -> &[Leaf] {
        &self.leaves
    }
}

impl ScopeKind {
    pub fn new(members: &Members<'_>, names: &Names<'_>) -> Result<Self, RegistryError> {
        let text = members.required_string("scope")?;
        let place = members.within("scope");

        match text {
            "tree" => Ok(Self::Tree),
            "overlay" => Ok(Self::Overlay),
            _ => {
                let Some(product) = text.strip_prefix("product:") else {
                    return Err(RegistryError::new(&place, Violation::Scope(text.into())));
                };
                let product = names.product_id(product, &place)?;
                Ok(Self::Product(product))
            }
        }
    }

    pub fn is_local(self) -> bool {
        match self {
            Self::Tree | Self::Overlay => true,
            Self::Product(_) => false,
        }
    }

    pub fn product(self) -> Option<ProductId> {
        match self {
            Self::Product(product) => Some(product),
            Self::Tree | Self::Overlay => None,
        }
    }

    // The kind of the scopes it lives in, by the name `ScopePlace::kind_name` gives a scope's.
    pub fn kind_name(self) -> &'static str {
        match self {
            Self::Product(_) => ScopePlace::PRODUCT_KIND,
            Self::Tree => ScopePlace::TREE_KIND,
            Self::Overlay => ScopePlace::OVERLAY_KIND,
        }
    }
}

impl Origins {
    pub fn new(members: &Members<'_>) -> Result<Self, RegistryError> {
        let Some(names) = members.names("origins", Name::Text, 1)? else {
            return Err(RegistryError::new(
                members.place(),
                Violation::MissingMember("origins".into()),
            ));
        };

        if let Some(other) = names.iter().find(|origin| !matches!(**origin, "replica" | "server")) {
            return Err(RegistryError::new(
                &members.within("origins"),
                Violation::NotOneOf((*other).into(), "replica or server"),
            ));
        }

        Ok(Self {
            replica: names.contains(&"replica"),
            server: names.contains(&"server"),
        })
    }

    pub fn replica(&self) -> bool {
        self.replica
    }

    pub fn server(&self) -> bool {
        self.server
    }
}

impl DeadRows {
    pub fn new(members: &Members<'_>) -> Result<Option<Self>, RegistryError> {
        match members.string("deadRows")? {
            None => Ok(None),
            Some("keep") => Ok(Some(Self::Keep)),
            Some("spent") => Ok(Some(Self::Spent)),
            Some(other) => Err(RegistryError::new(
                &members.within("deadRows"),
                Violation::NotOneOf(other.into(), "keep or spent"),
            )),
        }
    }
}
