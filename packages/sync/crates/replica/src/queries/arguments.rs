use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::ScopeRef;
use sync_core::json::{Json, Object};

use crate::errors::FrameFault;
use crate::model::references::RecordName;

// The records a reader of one type is asked of: a scope, and a type that scope holds, as a gesture's change names one.
#[derive(Debug)]
pub struct ScopeType {
    scope: ScopeRef,
    type_decl: Arc<TypeDecl>,
}

impl ScopeType {
    pub fn new(scope: ScopeRef, type_decl: Arc<TypeDecl>) -> Self {
        Self { scope, type_decl }
    }

    // The `scope` and the `type` among a query's arguments. A type of another kind of scope is none of this one: its rows would be looked for where none is kept.
    pub fn decode(registry: &Registry, members: &Object) -> Result<Self, FrameFault> {
        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        let declared = members.get("type").and_then(Json::as_str);
        let declared = declared.and_then(|type_name| registry.type_decl(type_name));
        let in_scope =
            declared.filter(|declared| Some(declared.scope()) == registry.scope_kind(&scope));
        let type_decl = in_scope.ok_or(FrameFault::shape("args.type", "a type its scope holds"))?;

        Ok(Self::new(scope, type_decl.clone()))
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }
}

// The records a reader by name is asked of: a scope, and the names of records there, each a type and an id as a view's `visible` names one.
#[derive(Debug)]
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
}
