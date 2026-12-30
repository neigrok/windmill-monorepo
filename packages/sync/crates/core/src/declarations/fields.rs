use std::collections::BTreeMap;

use crate::declarations::domain::{Bounds, Domain, Shape};
use crate::declarations::names::{FieldNames, Name, Names};
use crate::declarations::reader::Members;
use crate::digest::RegistryFingerprint;
use crate::errors::{RegistryError, Violation};
use crate::id::{FieldId, TypeId};
use crate::json::Json;

// One field of a type of one registry: its lattice or kind, its writer, and what its values may hold.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldDecl {
    registry_fingerprint: RegistryFingerprint,
    id: FieldId,
    name: Box<str>,
    owner: TypeId,
    kind: FieldKind,
    writer: Writer,
    target: Option<TypeId>,
    parent: bool,
    bounds: Option<Bounds>,
    blank_forgets: bool,
    domain: Option<Domain>,
    opens: Option<Box<[Box<str>]>>,
    default: Option<Json>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Lww,
    Ranked(BTreeMap<Box<str>, i64>),
    Fww,
    Const,
    Time,
    Serial(Box<[FieldId]>),
    Text,
}

impl FieldDecl {
    const MEMBERS: &[&str] = &[
        "kind",
        "writer",
        "ref",
        "parent",
        "unit",
        "min",
        "max",
        "blankForgets",
        "domain",
        "serialNext",
        "rank",
        "opens",
        "default",
        "refPaths",
    ];

    pub(crate) fn new(
        name: &str,
        document: &Json,
        place: &str,
        registry_fingerprint: RegistryFingerprint,
        owner: TypeId,
        names: &Names<'_>,
        siblings: &FieldNames<'_>,
    ) -> Result<Self, RegistryError> {
        let members = Members::new(document, place, Self::MEMBERS)?;
        let id = siblings.field_id(name, place)?;
        let kind = FieldKind::new(&members, siblings)?;

        let writer = Writer::new(&members)?;
        let target = members
            .string("ref")?
            .map(|target| names.type_id(target, &members.within("ref")))
            .transpose()?;
        let parent = members.truth("parent")?;

        let bounds = Bounds::new(&members)?;
        let blank_forgets = members.truth("blankForgets")?;
        let domain = members
            .get("domain")
            .map(|domain| Domain::new(domain, &members.within("domain")))
            .transpose()?;
        let opens = members.names("opens", Name::Text, 1)?;
        let default = members.get("default").cloned();

        if parent && target.is_none() {
            return Err(RegistryError::new(place, Violation::ParentWithoutRef));
        }
        if matches!(kind, FieldKind::Serial(_)) && writer != Writer::Server {
            return Err(RegistryError::new(place, Violation::ClientSerial));
        }
        if matches!(kind, FieldKind::Text) && bounds.and_then(|bounds| bounds.max()).is_none() {
            return Err(RegistryError::new(place, Violation::TextWithoutMax));
        }
        if blank_forgets && !matches!(kind, FieldKind::Text) {
            return Err(RegistryError::new(
                place,
                Violation::ForgetsOffText(kind.name()),
            ));
        }
        if opens.is_some() && writer != Writer::Server {
            return Err(RegistryError::new(place, Violation::OpensClientWritten));
        }
        if default.is_some() && !kind.is_lattice() {
            return Err(RegistryError::new(
                place,
                Violation::DefaultOffLattice(kind.name()),
            ));
        }
        if members.has("refPaths") && target.is_some() {
            return Err(RegistryError::new(place, Violation::RefAndRefPaths));
        }
        if members.has("refPaths")
            && !matches!(kind, FieldKind::Lww | FieldKind::Fww | FieldKind::Const)
        {
            return Err(RegistryError::new(
                place,
                Violation::RefPathsKind(kind.name()),
            ));
        }

        let values = domain.as_ref().and_then(|domain| match domain.shape() {
            Shape::String { values, .. } => values.as_deref(),
            Shape::Number { .. }
            | Shape::Boolean
            | Shape::FracKey
            | Shape::Stamp
            | Shape::Id
            | Shape::Json
            | Shape::Array { .. }
            | Shape::Object { .. } => None,
        });
        let outside = opens.iter().flatten().find(|opened| {
            values.is_some_and(|values| !values.iter().any(|value| &**value == **opened))
        });
        if let Some(outside) = outside {
            return Err(RegistryError::new(
                place,
                Violation::OpensOutsideDomain((*outside).into()),
            ));
        }

        Ok(Self {
            registry_fingerprint,
            id,
            name: name.into(),
            owner,
            kind,
            writer,
            target,
            parent,
            bounds,
            blank_forgets,
            domain,
            opens: opens.map(|opens| opens.into_iter().map(Box::from).collect()),
            default,
        })
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.registry_fingerprint
    }

    pub fn id(&self) -> FieldId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn owner(&self) -> TypeId {
        self.owner
    }

    pub fn kind(&self) -> &FieldKind {
        &self.kind
    }

    pub fn writer(&self) -> Writer {
        self.writer
    }

    pub fn target(&self) -> Option<TypeId> {
        self.target
    }

    pub fn parent(&self) -> bool {
        self.parent
    }

    // Whether its values are ids of records: a `ref` on a kind that holds none names nothing.
    pub fn names_records(&self) -> bool {
        self.target.is_some() && self.kind.holds_ids()
    }

    // A read by ref finds records by every declared id-holding ref but the parent, which children are read by.
    pub fn is_findable(&self) -> bool {
        self.names_records() && !self.parent
    }

    pub fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }

    // Whether a blank text of this field forgets every older version of it.
    pub fn blank_forgets(&self) -> bool {
        self.blank_forgets
    }

    pub fn domain(&self) -> Option<&Domain> {
        self.domain.as_ref()
    }

    // Whether its values are places: the records of its type are in the order of such a field.
    pub fn orders_records(&self) -> bool {
        self.domain.as_ref().is_some_and(|domain| matches!(domain.shape(), Shape::FracKey))
    }

    pub fn opens(&self) -> Option<&[Box<str>]> {
        self.opens.as_deref()
    }

    pub fn default(&self) -> Option<&Json> {
        self.default.as_ref()
    }
}

impl FieldKind {
    // The kind a field declares: serialNext and rank read for their shape whatever the kind, each used only by its own.
    pub fn new(members: &Members<'_>, siblings: &FieldNames<'_>) -> Result<Self, RegistryError> {
        let kind = members.required_string("kind")?;

        let next = members.names("serialNext", Name::Member, 0)?;
        let next = next
            .map(|next| siblings.field_ids(&next, &members.within("serialNext")))
            .transpose()?;

        let ranks = match members.object("rank")? {
            None => None,
            Some(declared) => {
                let mut ranks = BTreeMap::new();
                for (value, rank) in declared.members() {
                    let Some(rank) = rank.as_number().and_then(|rank| rank.safe_integer()) else {
                        let violation = Violation::RankNotInteger(value.clone());
                        return Err(RegistryError::new(&members.within("rank"), violation));
                    };
                    ranks.insert(value.clone(), rank);
                }
                if ranks.is_empty() {
                    let violation = Violation::TooFew {
                        length: 0,
                        least: 1,
                    };
                    return Err(RegistryError::new(&members.within("rank"), violation));
                }
                Some(ranks)
            }
        };

        match kind {
            "lww" => Ok(Self::Lww),
            "fww" => Ok(Self::Fww),
            "const" => Ok(Self::Const),
            "time" => Ok(Self::Time),
            "text" => Ok(Self::Text),
            "ranked" => {
                let Some(ranks) = ranks else {
                    let violation = Violation::MissingMember("rank".into());
                    return Err(RegistryError::new(members.place(), violation));
                };
                Ok(Self::Ranked(ranks))
            }
            "serial" => {
                let Some(next) = next else {
                    let violation = Violation::MissingMember("serialNext".into());
                    return Err(RegistryError::new(members.place(), violation));
                };
                Ok(Self::Serial(next))
            }
            other => Err(RegistryError::new(
                &members.within("kind"),
                Violation::NotOneOf(
                    other.into(),
                    "lww, ranked, fww, const, time, serial or text",
                ),
            )),
        }
    }

    pub fn is_lattice(&self) -> bool {
        match self {
            Self::Lww | Self::Ranked(_) | Self::Fww | Self::Const | Self::Time => true,
            Self::Serial(_) | Self::Text => false,
        }
    }

    // The registers whose `ref` holds the target's record ids; any other kind holds none, whatever its `ref` says.
    pub fn holds_ids(&self) -> bool {
        match self {
            Self::Lww | Self::Fww | Self::Const => true,
            Self::Ranked(_) | Self::Time | Self::Serial(_) | Self::Text => false,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Lww => "lww",
            Self::Ranked(_) => "ranked",
            Self::Fww => "fww",
            Self::Const => "const",
            Self::Time => "time",
            Self::Serial(_) => "serial",
            Self::Text => "text",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Writer {
    Client,
    Server,
}

impl Writer {
    pub fn new(members: &Members<'_>) -> Result<Self, RegistryError> {
        match members.required_string("writer")? {
            "client" => Ok(Self::Client),
            "server" => Ok(Self::Server),
            other => Err(RegistryError::new(
                &members.within("writer"),
                Violation::NotOneOf(other.into(), "client or server"),
            )),
        }
    }
}
