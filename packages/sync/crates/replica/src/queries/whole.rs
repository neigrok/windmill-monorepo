use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

use crate::errors::Stopped;
use crate::model::cursor_rec::CursorRec;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::model::scope_records::KnownScope;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::entity::Entity;
use crate::store::slice::{Found, SliceReader};

// Whether all of a scope is here. Its own rows do not tell: until its first pull ended, more may be on its way. There is no more of one that is known to be gone or not found, nor of any while nobody is signed in.
#[derive(Debug)]
pub struct WholeQuery {
    scope: ScopeRef,
}

impl WholeQuery {
    pub const NAME: &'static str = "whole";

    pub fn new(scope: ScopeRef) -> Self {
        Self { scope }
    }
}

impl TypedQuery for WholeQuery {
    type Answer = bool;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // It asks the scope alone and not whether the replica follows it, which every governing record decides, and every entry of the queue.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Binding).with(BasisPart::Arrival(self.scope.clone()))
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let Some(active) = replicas.active() else {
            return Ok(true);
        };
        match active.state() {
            ReplicaState::Bound(_) => {}
            ReplicaState::Anon | ReplicaState::Dormant(_) => return Ok(true),
        }

        let cursor = reader.find(&CursorRec::key(active.handle(), &self.scope));
        let known = reader.find(&KnownScope::key(active.handle(), &self.scope));
        let has_arrived = match cursor {
            Found::Body(cursor) => CursorRec::read(cursor, &[], registry)?.booted(),
            Found::Absent => false,
            Found::Lacking => return Err(Stopped::Lacking),
        };
        let is_no_more = match known {
            Found::Body(_) => true,
            Found::Absent => false,
            Found::Lacking => return Err(Stopped::Lacking),
        };
        Ok(has_arrived || is_no_more)
    }
}
