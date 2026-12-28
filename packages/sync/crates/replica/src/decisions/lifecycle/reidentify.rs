use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::identity::{IdKind, Minted};
use crate::instance::actor::EngineActor;
use crate::instance::value::Instance;
use crate::model::device_meta::DeviceMeta;
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, Event, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The server says the active replica's id is another device's too: the replica takes a new one, numbers from one again and sends again what it had sent, and the instance stamps under a new actor.
#[derive(Clone, Debug)]
pub struct Reidentify {
    instance: Instance,
    replica_id: Option<ReplicaId>,
    actor: Option<EngineActor>,
}

impl Reidentify {
    pub const NAME: &'static str = "reidentify";

    pub fn new(
        instance: Instance,
        replica_id: Option<ReplicaId>,
        actor: Option<EngineActor>,
    ) -> Self {
        Self {
            instance,
            replica_id,
            actor,
        }
    }

    // The same request with an id its host minted for it since: a replica id or an actor. It takes no gesture id and no fork guard.
    pub(crate) fn with_minted(mut self, minted: Minted) -> Self {
        match minted {
            Minted::Replica(replica) => self.replica_id = Some(replica),
            Minted::Actor(actor) => self.actor = Some(actor),
            Minted::Gesture(_) | Minted::ForkGuard(_) => {}
        }
        self
    }

    // The corpus's step says nothing: its replica is the active one.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let members = args.as_object().filter(|args| args.holds_only(&[]));
        members.ok_or(FrameFault::shape("args", "nothing"))?;

        let actor = match given.take_actors().as_slice() {
            [] => None,
            [actor] => Some(*actor),
            [_, _, ..] => {
                let one_actor = "one actor at most: an instance bears one";
                return Err(FrameFault::shape("args.actors", one_actor));
            }
        };
        let replica_id = match given.take_replica_ids().as_slice() {
            [] => None,
            [replica] => Some(*replica),
            [_, _, ..] => {
                let one_id = "one replica id at most: one replica takes a new one";
                return Err(FrameFault::shape("args.replicaIds", one_id));
            }
        };

        Ok(Self::new(instance, replica_id, actor))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let handle = active.handle();

        let sent = [KeySet::standing(handle, EntryState::Sent.name())];
        let sent = Queue::read(reader, registry, &sent, &Ending::none())?;
        let sent = sent.ok_or(Stopped::Lacking)?;
        let (Some(replica), Some(actor)) = (self.replica_id, self.actor) else {
            let lacked_replica = self.replica_id.is_none().then_some(IdKind::Replica);
            let lacked_actor = self.actor.is_none().then_some(IdKind::Actor);
            let lacked = lacked_replica.into_iter().chain(lacked_actor);
            return Err(Stopped::LackingIds(lacked.collect()));
        };

        batch.put(&active.clone().reidentified(replica));
        batch.put(&device.letting_go(&[*active.replica()]));
        let mut change = StoreChange::new();
        for entry in sent.entries() {
            batch.put(&entry.clone().reidentified());
            change = change.with_entry(entry.local_id());
        }

        let changed = Event::ActiveReplicaChanged {
            previous: *active.replica(),
            replica,
        };
        let instance = self.instance.clone().with_actor(actor);
        let decided = Decided::new().with_change(change).with_instance(instance);
        Ok(decided.with_events(vec![changed]))
    }
}
