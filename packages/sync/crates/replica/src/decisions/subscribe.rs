use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::open::OpenScope;
use crate::instance::value::Instance;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::model::scope_records::{KnownKind, KnownScope};
use crate::outcome::{Decided, DecidedAnswer, Next, Outbound};
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::Key;
use crate::store::selection::KeySet;
use crate::store::slice::{Found, SliceReader};

// A product opens a tree, or the account's overlay of one: one more holder of it in this tab, told to the others.
#[derive(Clone, Debug)]
pub struct Subscribe {
    scope: OpenScope,
    instance: Instance,
}

impl Subscribe {
    pub const NAME: &'static str = "subscribe";

    pub fn new(scope: OpenScope, instance: Instance) -> Self {
        Self { scope, instance }
    }

    // The arguments of the corpus's step: the scope, a tree or an overlay. A product's scope and a device's are no scope anybody opens, and no act of a person names one here, so it is a fault of the call's shape and no refusal.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let members = args.as_object().filter(|members| members.holds_only(&["scope"]));
        let members = members.ok_or(FrameFault::shape("args", "a scope and nothing else"))?;

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.as_ref().and_then(OpenScope::new);
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a tree or an overlay"))?;

        Ok(Self::new(scope, instance))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // The holder is counted whatever the store knows of the scope: every subscribe is let go once.
        let open = self.instance.open().clone().with_holder(&self.scope);
        let told = Outbound::Scopes(open.held());
        let instance = self.instance.clone().with_open(open);
        let decided =
            Decided::new().with_instance(instance.clone()).with_next(Next::new().with_send(told));

        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica knows nothing of any scope.
        let Some(active) = replicas.active() else {
            return Ok(decided);
        };
        let handle = active.handle();

        // A bound replica that opens a tree opens its own overlay of it too. Both are asked after before either is read, so one load brings them.
        let scope = self.scope.scope();
        let overlay = match (&self.scope, active.state()) {
            (OpenScope::Tree(tree), ReplicaState::Bound(_)) => {
                Some(ScopeRef::Overlay(tree.clone()))
            }
            (OpenScope::Tree(_), ReplicaState::Anon | ReplicaState::Dormant(_)) => None,
            (
                OpenScope::Overlay(_),
                ReplicaState::Anon | ReplicaState::Bound(_) | ReplicaState::Dormant(_),
            ) => None,
        };
        let asked = [Some(scope.clone()), overlay.clone()].into_iter().flatten();
        let keys: Vec<Key> = asked.map(|asked| KnownScope::key(handle, &asked)).collect();
        let found: Vec<Found<'_>> = keys.iter().map(|key| reader.find(key)).collect();

        let mut known = Vec::new();
        for found in found {
            match found {
                Found::Body(body) => known.push(KnownScope::read(body, &[], registry)?),
                Found::Absent => {}
                Found::Lacking => return Err(Stopped::Lacking),
            }
        }

        // A scope known gone is gone for good: its subscribe changes nothing in the store.
        if known.iter().any(|known| *known.scope() == scope && known.kind() == KnownKind::Gone) {
            return Ok(decided.with_answer(DecidedAnswer::Gone));
        }

        // A scope not found is asked for again, so what was learned of it goes, and with a tree what was learned of its overlay. An overlay known gone stays so.
        let not_found = known.iter().filter(|known| known.kind() == KnownKind::NotFound);
        let awaited = not_found.clone().map(KnownScope::scope).cloned().collect();
        let forgotten: BTreeSet<Key> = not_found.flat_map(Entity::keys).collect();
        if !forgotten.is_empty() {
            batch.delete(KeySet::keys(forgotten));
        }

        let followed = match (&self.scope, active.state()) {
            (OpenScope::Overlay(_), ReplicaState::Anon) => None,
            (OpenScope::Tree(_) | OpenScope::Overlay(_), _) => Some(scope),
        };
        let gone = |scope: &ScopeRef| {
            known.iter().any(|known| known.scope() == scope && known.kind() == KnownKind::Gone)
        };
        let overlay = overlay.filter(|overlay| !gone(overlay));
        let followed: Vec<ScopeRef> = followed.into_iter().chain(overlay).collect();
        let puller = instance.puller().clone().subscribed(&followed);
        Ok(decided.with_instance(instance.with_puller(puller)).with_arrived(awaited))
    }
}
