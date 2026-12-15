use std::sync::Arc;

use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::FieldId;
use sync_core::json::Json;
use sync_core::record::{Record, Register};

use crate::errors::ProbeError;

// A field the probe names in its code, resolved once when it binds, beside the type that owns it.
pub struct ProbeField {
    type_decl: Arc<TypeDecl>,
    id: FieldId,
}

impl ProbeField {
    pub fn new(
        registry: &Registry,
        type_name: &'static str,
        name: &'static str,
    ) -> Result<Self, ProbeError> {
        let type_decl = registry.type_decl(type_name).ok_or(ProbeError::NoType(type_name))?;
        let field = type_decl.field(name).ok_or(ProbeError::NoField { type_name, name })?;

        Ok(Self {
            type_decl: Arc::clone(type_decl),
            id: field.id(),
        })
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    pub fn decl(&self) -> &FieldDecl {
        let Some(field) = self.type_decl.field_by_id(self.id) else {
            unreachable!("the field was resolved in this declaration when the probe bound");
        };
        field
    }

    // The value a record of the field's type holds there; null reads as unset, as the probe reads it.
    pub fn value<'r>(&self, record: &'r Record) -> Option<&'r Json> {
        let value = record.lattices().register(self.decl()).map(Register::value);
        value.filter(|value| !matches!(value, Json::Null))
    }
}
