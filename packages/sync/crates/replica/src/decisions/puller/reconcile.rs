use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::open::OpenScope;
use crate::instance::value::Instance;
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, Next, Outbound};
use crate::puller::reconciled::Reconciled;
use crate::queue::value::Queue;
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// What the replica holds of a scope it follows no more goes: because a product closed one, because another tab did, or because its host says so.
#[derive(Clone, Debug)]
pub struct Reconcile {
    cause: Cause,
    instance: Instance,
}

#[derive(Clone, Debug)]
enum Cause {
    // The set as the store has it.
    Set,
    // The same once this tab let go of a scope it held open.
    Closed(OpenScope),
    // A set its caller names, whatever the store has.
    Named(Vec<ScopeRef>),
}

impl Reconcile {
    pub const NAME: &'static str = "reconcile";
    pub const UNSUBSCRIBE: &'static str = "unsubscribe";

    pub fn new(instance: Instance) -> Self {
        Self {
            cause: Cause::Set,
            instance,
        }
    }

    // A product closes what it opened.
    pub fn unsubscribe(scope: OpenScope, instance: Instance) -> Self {
        Self {
            cause: Cause::Closed(scope),
            instance,
        }
    }

    // A set the proof's steps name; no host does.
    pub fn named(set: Vec<ScopeRef>, instance: Instance) -> Self {
        Self {
            cause: Cause::Named(set),
            instance,
        }
    }

    pub fn name(&self) -> &'static str {
        match self.cause {
            Cause::Set | Cause::Named(_) => Self::NAME,
            Cause::Closed(_) => Self::UNSUBSCRIBE,
        }
    }

    pub fn decode(name: &str, args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let scope = |scope: &Json| ScopeRef::new(scope.as_str()?).ok();
        if name == Self::UNSUBSCRIBE {
            let members = args.as_object().filter(|members| members.holds_only(&["scope"]));
            let closed = members.and_then(|members| scope(members.get("scope")?));
            let closed = closed.as_ref().and_then(OpenScope::new);
            let closed = closed.ok_or(FrameFault::shape("args.scope", "a tree or an overlay"))?;
            return Ok(Self::unsubscribe(closed, instance));
        }

        let members = args.as_object().filter(|members| members.holds_only(&["scopes"]));
        let members = members.ok_or(FrameFault::shape("args", "scopes or nothing"))?;
        let Some(named) = members.get("scopes") else {
            return Ok(Self::new(instance));
        };
        let named = named.as_array().and_then(|named| named.iter().map(scope).collect());
        let named = named.ok_or(FrameFault::shape("args.scopes", "scopes"))?;
        Ok(Self::named(named, instance))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let open = match &self.cause {
            Cause::Closed(scope) => self.instance.open().clone().without_holder(scope),
            Cause::Set | Cause::Named(_) => self.instance.open().clone(),
        };
        let next = match &self.cause {
            Cause::Closed(_) => Next::new().with_send(Outbound::Scopes(open.held())),
            Cause::Set | Cause::Named(_) => Next::new(),
        };
        let instance = self.instance.clone().with_open(open);

        let replicas = Replicas::read(reader, registry)?.ok_or(Stopped::Lacking)?;
        let Some(meta) = replicas.active() else {
            return Ok(Decided::new().with_instance(instance).with_next(next));
        };
        let reconciled = Reconciled::read(reader, registry, meta.handle(), instance.open())?;
        let reconciled = match &self.cause {
            Cause::Named(set) => Reconciled::new(set.clone(), reconciled.closed().to_vec()),
            Cause::Set | Cause::Closed(_) => reconciled,
        };

        let actor = instance.actor().get();
        let mut work = Work::new(registry, meta.clone(), &Queue::new(Vec::new()), actor, 0);
        reconciled.apply(&mut work, reader)?;

        work.offload(batch);
        // The next run of the puller brings the socket into step with the set, though it has nothing to pull.
        let instance = instance.bound(&meta.binding());
        let puller = instance.puller().clone().reconciled(meta.binding(), reconciled.set());
        let puller = puller.joining();
        let doubts = instance.doubts().clone().kept(reconciled.set());
        let instance = instance.with_puller(puller).with_doubts(doubts);
        let decided = Decided::new().with_change(work.change()).with_next(next);
        Ok(decided.with_instance(instance))
    }
}
