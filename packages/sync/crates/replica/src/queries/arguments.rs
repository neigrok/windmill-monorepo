use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::ScopeRef;
use sync_core::json::{Json, Object};

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::view::{ViewPart, ViewSource};

// The records a reader of one type is asked of: a scope, and a type that scope holds, as a gesture's change names one.
#[derive(Clone, Debug)]
pub struct ScopeType {
    scope: ScopeRef,
    type_decl: Arc<TypeDecl>,
}

impl ScopeType {
    const NO_TYPE: FrameFault = FrameFault::shape("args.type", "a type its scope holds");

    // A scope and a type by its name, held to the registry where it is made, so a host that makes one and a call that names one are answered alike. A type of another kind of scope is none of this one: its rows would be looked for where none is kept.
    pub fn new(registry: &Registry, scope: ScopeRef, type_name: &str) -> Result<Self, FrameFault> {
        let declared = registry.type_decl(type_name);
        let in_scope =
            declared.filter(|declared| Some(declared.scope()) == registry.scope_kind(&scope));
        let type_decl = in_scope.ok_or(Self::NO_TYPE)?.clone();

        Ok(Self { scope, type_decl })
    }

    // The `scope` and the `type` among a query's arguments.
    pub fn decode(registry: &Registry, members: &Object) -> Result<Self, FrameFault> {
        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;
        let type_name = members.get("type").and_then(Json::as_str).ok_or(Self::NO_TYPE)?;

        Self::new(registry, scope, type_name)
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub(crate) fn basis(&self) -> Basis {
        let type_name = self.type_decl.name().into();
        Basis::default().with(BasisPart::Type(self.scope.clone(), type_name))
    }
}

// The records a reader by name is asked of: a scope, and the names of records there, each a type and an id as a view's `visible` names one.
#[derive(Clone, Debug)]
pub struct ScopeNames {
    scope: ScopeRef,
    names: BTreeSet<RecordName>,
}

impl ScopeNames {
    pub fn new(scope: ScopeRef, names: BTreeSet<RecordName>) -> Self {
        Self { scope, names }
    }

    // The `scope` and the `names` among a query's arguments. A name said twice is no list of names, since nothing a call says is dropped.
    pub fn decode(members: &Object) -> Result<Self, FrameFault> {
        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        let names = members.get("names").and_then(RecordName::decode_each_once);
        let names = names.ok_or(FrameFault::shape(
            "args.names",
            "each a type and an id, each once",
        ))?;

        Ok(Self::new(scope, names))
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn names(&self) -> &BTreeSet<RecordName> {
        &self.names
    }

    pub(crate) fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Records(self.scope.clone(), self.names.clone()))
    }
}

// The records a view is asked of: all a scope holds, those of one type, or those named. Each holds its scope with what was held to it where it was made.
#[derive(Clone, Debug)]
pub enum ScopePart {
    Whole(ScopeRef),
    OneType(ScopeType),
    Named(ScopeNames),
}

impl ScopePart {
    // The part among a query's arguments: the scope, which asks for every record, with `names` for the records named and no other, or with `type` for those of one type.
    pub fn decode(registry: &Registry, members: &Object) -> Result<Self, FrameFault> {
        match (members.get("names"), members.get("type")) {
            (None, None) => {
                let scope = members.get("scope").and_then(Json::as_str);
                let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;
                Ok(Self::Whole(scope))
            }
            (None, Some(_)) => Ok(Self::OneType(ScopeType::decode(registry, members)?)),
            (Some(_), None) => Ok(Self::Named(ScopeNames::decode(members)?)),
            (Some(_), Some(_)) => Err(FrameFault::shape(
                "args",
                "the names of records or one type, and not both",
            )),
        }
    }

    pub fn scope(&self) -> &ScopeRef {
        match self {
            Self::Whole(scope) => scope,
            Self::OneType(of_type) => of_type.scope(),
            Self::Named(named) => named.scope(),
        }
    }

    // The rows of the active replica's records and what is queued for them, asked together, so one load brings both. A store of no active replica holds neither.
    pub(crate) fn read(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<(ViewSource, Queue), Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let scope = self.scope();
        let part = self.view_part();
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(scope.clone(), part, Vec::new());
            return Ok((nothing, Queue::new(Vec::new())));
        };
        let handle = active.handle();

        let source = ViewSource::read(reader, registry, handle, scope, &part)?;
        let writings = part.writings(registry, handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        source.zip(queue).ok_or(Stopped::Lacking)
    }

    pub(crate) fn basis(&self) -> Basis {
        match self {
            Self::Whole(scope) => Basis::default().with(BasisPart::Scope(scope.clone())),
            Self::OneType(of_type) => of_type.basis(),
            Self::Named(named) => named.basis(),
        }
    }

    // The same part as a view's source reads its rows by.
    pub fn view_part(&self) -> ViewPart {
        match self {
            Self::Whole(_) => ViewPart::Whole,
            Self::OneType(of_type) => ViewPart::OneType(of_type.type_decl().id()),
            Self::Named(named) => ViewPart::Named(named.names().clone()),
        }
    }
}
