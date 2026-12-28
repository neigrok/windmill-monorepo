use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::decisions::renewal::Renewal;
use crate::errors::{FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::identity::Minted;
use crate::instance::actor::EngineActor;
use crate::instance::value::Instance;
use crate::model::device_meta::DeviceMeta;
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::Replicas;
use crate::outcome::Decided;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The server says the active replica's id is another device's too: the replica takes a new one, numbers from one again and sends again what it had sent, and the instance stamps under a new actor.
#[derive(Clone, Debug)]
pub struct Reidentify {
    instance: Instance,
    renewal: Renewal,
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
            renewal: Renewal::new(replica_id, actor),
        }
    }

    // The same request with an id its host minted for it since: a replica id or an actor. It takes no gesture id and no fork guard.
    pub(crate) fn with_minted(mut self, minted: Minted) -> Self {
        self.renewal = self.renewal.with_minted(minted);
        self
    }

    // The corpus's step says nothing: its replica is the active one.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let members = args.as_object().filter(|args| args.holds_only(&[]));
        members.ok_or(FrameFault::shape("args", "nothing"))?;

        Ok(Self {
            renewal: Renewal::decode(given)?,
            ..Self::new(instance, None, None)
        })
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
        let sent = [KeySet::standing(active.handle(), EntryState::Sent.name())];
        let sent = Queue::read(reader, registry, &sent, &Ending::none())?;
        let sent = sent.ok_or(Stopped::Lacking)?;

        let actor = self.instance.actor().get();
        let mut work = Work::new(registry, active.clone(), &sent, actor, 0);
        let (replica, actor) = self.renewal.ids()?;
        work.reidentify(replica);

        work.offload(batch);
        batch.put(&device.letting_go(&[*active.replica()]));
        let instance = self.instance.clone().with_actor(actor);
        let decided = Decided::new().with_change(work.change()).with_instance(instance);
        Ok(decided.with_events(Renewal::told(*active.replica(), replica)))
    }
}
