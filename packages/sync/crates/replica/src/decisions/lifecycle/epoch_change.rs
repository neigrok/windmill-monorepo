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
use crate::model::replica_meta::Replicas;
use crate::outcome::Decided;
use crate::queue::value::Queue;
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// The server was restored, and says so by another epoch: what it answered since the copy it was restored from may be gone. The active replica sends every write again that no answer of this epoch covers, reads every scope anew and takes a new id, and the instance stamps under a new actor. What a view draws of the confirmed rows stands until each scope is read.
#[derive(Clone, Debug)]
pub struct EpochChange {
    epoch: Box<str>,
    instance: Instance,
    renewal: Renewal,
}

impl EpochChange {
    pub const NAME: &'static str = "epochChange";

    pub fn new(
        epoch: &str,
        instance: Instance,
        replica_id: Option<ReplicaId>,
        actor: Option<EngineActor>,
    ) -> Self {
        Self {
            epoch: epoch.into(),
            instance,
            renewal: Renewal::new(replica_id, actor),
        }
    }

    // The same request with an id its host minted for it since: a replica id or an actor. It takes no gesture id and no fork guard.
    pub(crate) fn with_minted(mut self, minted: Minted) -> Self {
        self.renewal = self.renewal.with_minted(minted);
        self
    }

    // The argument of the corpus's step: the epoch the server is in.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let members = args.as_object().filter(|args| args.holds_only(&["epoch"]));
        let members = members.ok_or(FrameFault::shape("args", "an epoch, and nothing else"))?;
        let epoch = members.get("epoch").and_then(Json::as_str);
        let epoch = epoch.ok_or(FrameFault::shape("args.epoch", "an epoch"))?;

        Ok(Self {
            renewal: Renewal::decode(given)?,
            ..Self::new(epoch, instance, None, None)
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
        let actor = self.instance.actor().get();
        let mut work = Work::new(registry, active.clone(), &Queue::new(Vec::new()), actor, 0);
        work.change_epoch(reader, &self.epoch)?;
        let (replica, actor) = self.renewal.ids()?;
        work.reidentify(replica);

        work.offload(batch);
        batch.put(&device.letting_go(&[*active.replica()]));
        let instance = self.instance.clone().with_actor(actor);
        let decided = Decided::new().with_change(work.change()).with_instance(instance);
        Ok(decided.with_events(Renewal::told(*active.replica(), replica)))
    }
}
