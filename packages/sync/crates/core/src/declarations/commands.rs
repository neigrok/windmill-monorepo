use crate::declarations::domain::Domain;
use crate::declarations::leaves::Leaf;
use crate::declarations::names::{Name, Names};
use crate::declarations::reader::Members;
use crate::declarations::types::{Origins, ScopeKind};
use crate::errors::{RegistryError, Violation};
use crate::id::{CommandId, TypeId};
use crate::json::Json;

// One command of §2.4: where it runs, who may send it, its arguments and the types it predicts.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandDecl {
    id: CommandId,
    name: Box<str>,
    scope: ScopeKind,
    origins: Origins,
    server_internal: bool,
    arguments: Box<[ArgumentDecl]>,
    predicts: Box<[TypeId]>,
    scoped_effects: bool,
    engine: Option<EngineCommand>,
    inverse: bool,
    before_pull: bool,
    leaves: Box<[Leaf]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArgumentDecl {
    name: Box<str>,
    kind: ArgumentKind,
    optional: bool,
    domain: Option<Domain>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgumentKind {
    Json,
    Time,
    Instant,
    Ref(TypeId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineCommand {
    Capture,
    Restore,
}

impl CommandDecl {
    const MEMBERS: &[&str] = &[
        "name",
        "scope",
        "origins",
        "serverInternal",
        "args",
        "predicts",
        "scopedEffects",
        "engine",
        "inverse",
        "beforePull",
        "refPaths",
    ];

    pub fn new(document: &Json, names: &Names<'_>) -> Result<Self, RegistryError> {
        let name = document.get("name").and_then(Json::as_str).unwrap_or_default();
        let members = Members::new(document, &format!("commands.{name}"), Self::MEMBERS)?;
        let name = members.name("name", Name::Command)?;
        let id = names.command_id(name, members.place())?;
        let place = members.place().to_owned();

        let scope = ScopeKind::new(&members, names)?;
        let origins = Origins::new(&members)?;
        let Some(server_internal) = members.boolean("serverInternal")? else {
            return Err(RegistryError::new(
                &place,
                Violation::MissingMember("serverInternal".into()),
            ));
        };
        let scoped_effects = members.truth("scopedEffects")?;
        let inverse = members.truth("inverse")?;
        let before_pull = members.boolean("beforePull")?.unwrap_or(false);
        let engine = EngineCommand::new(&members)?;
        let predicts = members.names("predicts", Name::Member, 0)?.unwrap_or_default();
        let predicts = predicts
            .iter()
            .map(|predicted| names.type_id(predicted, &members.within("predicts")))
            .collect::<Result<Box<[TypeId]>, _>>()?;

        let Some(declared) = members.declarations("args", Name::Member)? else {
            return Err(RegistryError::new(
                &place,
                Violation::MissingMember("args".into()),
            ));
        };
        let mut arguments = Vec::new();
        for (argument, argument_document) in &declared {
            let argument_place = format!("{}.{argument}", members.within("args"));
            let argument = ArgumentDecl::new(argument, argument_document, &argument_place, names)?;
            arguments.push(argument);
        }

        if engine.is_some() && !scoped_effects {
            return Err(RegistryError::new(
                &place,
                Violation::EngineWithoutScopedEffects,
            ));
        }
        if engine.is_some() && !arguments.is_empty() {
            let violation = Violation::EngineWithArguments(arguments.len());
            return Err(RegistryError::new(&place, violation));
        }

        if engine == Some(EngineCommand::Restore) && predicts.is_empty() {
            return Err(RegistryError::new(
                &place,
                Violation::RestorePredictsNothing,
            ));
        }
        if engine == Some(EngineCommand::Restore) && members.has("refPaths") {
            return Err(RegistryError::new(&place, Violation::RestoreRefPaths));
        }

        if inverse {
            if !scoped_effects {
                let violation = Violation::InverseWithoutScopedEffects;
                return Err(RegistryError::new(&place, violation));
            }
            if engine.is_some() {
                return Err(RegistryError::new(&place, Violation::InverseEngine));
            }

            let argument_names: Vec<&str> = arguments.iter().map(ArgumentDecl::name).collect();
            let Some(input) = arguments.first().filter(|_| argument_names == ["input"]) else {
                let declared = argument_names.iter().map(|name| Box::from(*name)).collect();
                let violation = Violation::InverseArguments(declared);
                return Err(RegistryError::new(&place, violation));
            };
            if input.kind() != ArgumentKind::Json {
                let violation = Violation::InverseInputKind(input.kind().name());
                return Err(RegistryError::new(&place, violation));
            }
            if input.optional() {
                return Err(RegistryError::new(&place, Violation::InverseInputOptional));
            }
        }

        if server_internal && origins.replica() {
            return Err(RegistryError::new(
                &place,
                Violation::ServerInternalFromReplica,
            ));
        }
        if before_pull && !server_internal {
            return Err(RegistryError::new(&place, Violation::BeforePullNotInternal));
        }

        Ok(Self {
            id,
            name: name.into(),
            scope,
            origins,
            server_internal,
            arguments: arguments.into_boxed_slice(),
            predicts,
            scoped_effects,
            engine,
            inverse,
            before_pull,
            leaves: Box::new([]),
        })
    }

    pub fn with_leaves(self, leaves: Vec<Leaf>) -> Self {
        Self {
            leaves: leaves.into_boxed_slice(),
            ..self
        }
    }

    pub fn id(&self) -> CommandId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn scope(&self) -> ScopeKind {
        self.scope
    }

    pub fn origins(&self) -> Origins {
        self.origins
    }

    pub fn server_internal(&self) -> bool {
        self.server_internal
    }

    pub fn arguments(&self) -> &[ArgumentDecl] {
        &self.arguments
    }

    pub fn argument(&self, name: &str) -> Option<&ArgumentDecl> {
        let found = self.arguments.binary_search_by(|argument| argument.name().cmp(name));
        found.ok().map(|index| &self.arguments[index])
    }

    pub fn predicts(&self) -> &[TypeId] {
        &self.predicts
    }

    pub fn scoped_effects(&self) -> bool {
        self.scoped_effects
    }

    pub fn engine(&self) -> Option<EngineCommand> {
        self.engine
    }

    pub fn inverse(&self) -> bool {
        self.inverse
    }

    pub fn before_pull(&self) -> bool {
        self.before_pull
    }

    pub fn leaves(&self) -> &[Leaf] {
        &self.leaves
    }
}

impl ArgumentDecl {
    pub fn new(
        name: &str,
        document: &Json,
        place: &str,
        names: &Names<'_>,
    ) -> Result<Self, RegistryError> {
        let members = Members::new(document, place, &["type", "optional", "domain"])?;
        let kind = ArgumentKind::new(
            members.required_string("type")?,
            &members.within("type"),
            names,
        )?;
        let optional = members.boolean("optional")?.unwrap_or(false);
        let domain = members
            .get("domain")
            .map(|domain| Domain::new(domain, &members.within("domain")))
            .transpose()?;

        Ok(Self {
            name: name.into(),
            kind,
            optional,
            domain,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> ArgumentKind {
        self.kind
    }

    pub fn optional(&self) -> bool {
        self.optional
    }

    pub fn domain(&self) -> Option<&Domain> {
        self.domain.as_ref()
    }
}

impl ArgumentKind {
    pub fn new(text: &str, place: &str, names: &Names<'_>) -> Result<Self, RegistryError> {
        match text {
            "json" => Ok(Self::Json),
            "time" => Ok(Self::Time),
            "instant" => Ok(Self::Instant),
            _ => {
                let Some(target) =
                    text.strip_prefix("ref<").and_then(|rest| rest.strip_suffix('>'))
                else {
                    return Err(RegistryError::new(
                        place,
                        Violation::NotOneOf(text.into(), "json, time, instant or ref<type>"),
                    ));
                };
                Ok(Self::Ref(names.type_id(target, place)?))
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Time => "time",
            Self::Instant => "instant",
            Self::Ref(_) => "a ref",
        }
    }
}

impl EngineCommand {
    pub fn new(members: &Members<'_>) -> Result<Option<Self>, RegistryError> {
        match members.string("engine")? {
            None => Ok(None),
            Some("capture") => Ok(Some(Self::Capture)),
            Some("restore") => Ok(Some(Self::Restore)),
            Some(other) => Err(RegistryError::new(
                &members.within("engine"),
                Violation::NotOneOf(other.into(), "capture or restore"),
            )),
        }
    }
}
