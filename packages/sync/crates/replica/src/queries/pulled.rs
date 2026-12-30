use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::value::Instance;
use crate::model::cursor_rec::CursorRec;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::entity::Entity;
use crate::store::slice::{Found, SliceReader};
use crate::views::pulled_scope::PulledScope;
use crate::views::subscription_set::SubscriptionSet;

// How much of a scope the active replica received: whether its first pull is complete, whether one asked for since the engine started brought it to its head, and its checkpoint. It takes the instance, since a scope a tab holds open is followed.
#[derive(Debug)]
pub struct PulledQuery {
    scope: ScopeRef,
    instance: Instance,
}

impl PulledQuery {
    pub const NAME: &'static str = "pulled";

    pub fn new(scope: ScopeRef, instance: Instance) -> Self {
        Self { scope, instance }
    }

    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let no_scope = FrameFault::shape("args.scope", "a scope");
        let members = args.as_object().filter(|members| members.holds_only(&["scope"]));
        let members = members.ok_or(FrameFault::shape("args", "a scope"))?;

        let scope = members.get("scope").and_then(Json::as_str).ok_or(no_scope.clone())?;
        let scope = ScopeRef::new(scope).map_err(|_| no_scope)?;
        Ok(Self::new(scope, instance))
    }
}

impl TypedQuery for PulledQuery {
    type Answer = PulledScope;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // A decision names a scope whose first pull ended, but neither a checkpoint nor what the instance holds open.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica follows nothing.
        let Some(active) = replicas.active() else {
            return Ok(PulledScope::new(true, false, None, None));
        };
        let epoch = active.server_epoch();
        let is_whole = self.instance.puller().is_whole(&self.scope, &active.binding());

        let cursor = match reader.find(&CursorRec::key(active.handle(), &self.scope)) {
            Found::Body(cursor) => Some(CursorRec::read(cursor, &[], registry)?),
            Found::Absent => None,
            Found::Lacking => return Err(Stopped::Lacking),
        };
        let clean_seq = cursor.as_ref().and_then(|cursor| cursor.checkpoint(epoch));
        if cursor.is_some_and(|cursor| cursor.booted()) {
            return Ok(PulledScope::new(true, is_whole, epoch, clean_seq));
        }

        // The scopes a replica follows are asked for only where the scope's own record does not tell.
        let followed = SubscriptionSet::read(reader, registry, self.instance.open())?;
        let followed = followed.ok_or(Stopped::Lacking)?;
        let is_followed = followed.scopes().contains(&self.scope);
        Ok(PulledScope::new(!is_followed, is_whole, epoch, clean_seq))
    }
}
