use std::collections::BTreeMap;

use sync_core::declarations::fields::{FieldDecl, Writer};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::{ScopeKind, TypeDecl};
use sync_core::id::FieldId;
use sync_core::json::Json;
use sync_core::record::LifeState;

use crate::admission::identity::Op;
use crate::ports::product::{ServerDelta, Stamped, WriteStamp};
use crate::refusal::{Refusal, RefusalCode};

// §4.1 and §4.4: what a delta into one kind of scope must hold, whether an intent wrote it or a
// command or a check generated it.
pub struct DeltaShape<'r> {
    registry: &'r Registry,
    kind: ScopeKind,
    writer: Writer,
}

impl<'r> DeltaShape<'r> {
    pub fn new(registry: &'r Registry, kind: ScopeKind, writer: Writer) -> Self {
        Self {
            registry,
            kind,
            writer,
        }
    }

    // Its type in this kind, its id, its stamps, its fields' writers and values, its whole put, and an
    // op its born and life name, which no life of a lifeless type does.
    pub fn check(&self, delta: &ServerDelta) -> Result<(), Refusal> {
        let type_decl = delta.type_decl();
        let invalid = || Refusal::new(RefusalCode::Invalid);
        if type_decl.scope() != self.kind {
            return Err(invalid());
        }
        self.registry.check_id(type_decl, &delta.id().to_json()).map_err(|_| invalid())?;

        if delta.stamps().any(|stamp| !self.may_stamp(stamp)) {
            return Err(invalid());
        }

        for (field_id, register) in delta.registers() {
            let field = type_decl.field_by_id(*field_id).filter(|field| self.may_write(field));
            let field = field.ok_or_else(invalid)?;
            self.registry.check_field_value(field, register.value()).map_err(|_| invalid())?;
        }
        for field_id in delta.texts().keys() {
            let field = type_decl.field_by_id(*field_id).filter(|field| self.may_write(field));
            field.ok_or_else(invalid)?;
        }

        if type_decl.whole_put() && !Self::is_whole(type_decl, delta.life(), delta.registers()) {
            return Err(invalid());
        }
        if Op::new(type_decl, delta.born(), delta.life()).is_none() {
            return Err(invalid());
        }

        Ok(())
    }

    // No delta carries the unset stamp, and only the server leaves one for step 9 to mint.
    pub fn may_stamp(&self, stamp: WriteStamp) -> bool {
        match stamp {
            WriteStamp::Carried(stamp) => !stamp.is_unset(),
            WriteStamp::Minted => self.writer == Writer::Server,
        }
    }

    // §4.4: a client never writes a server-writer field.
    pub fn may_write(&self, field: &FieldDecl) -> bool {
        self.writer == Writer::Server || field.writer() == Writer::Client
    }

    // A whole put: a life, and when alive every client lattice field at the life's own stamp.
    pub fn is_whole(
        type_decl: &TypeDecl,
        life: Option<&Stamped<LifeState>>,
        registers: &BTreeMap<FieldId, Stamped<Json>>,
    ) -> bool {
        let Some(life) = life else {
            return false;
        };

        match life.value() {
            LifeState::Dead => registers.is_empty(),
            LifeState::Alive => type_decl.fields().iter().all(|field| {
                let client_lattice = field.writer() == Writer::Client && field.kind().is_lattice();
                let written = registers.get(&field.id());
                !client_lattice || written.is_some_and(|written| written.stamp() == life.stamp())
            }),
        }
    }
}
