use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::outbox_entry::{EndedEntry, IntentEvent};
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::outcome::{Decided, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// A person gives up what an account that signed out left here: its replica goes whole, with the work nobody sent.
#[derive(Clone, Debug)]
pub struct DiscardUnsent {
    replica: ReplicaId,
}

impl DiscardUnsent {
    pub const NAME: &'static str = "discardUnsent";

    pub fn new(replica: ReplicaId) -> Self {
        Self { replica }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["replica"]));
        let members = members.ok_or(FrameFault::shape("args", "a replica, and nothing else"))?;

        let replica = members.get("replica").and_then(Json::as_str);
        let replica = replica.and_then(|replica| ReplicaId::new(replica).ok());
        let replica = replica.ok_or(FrameFault::shape("args.replica", "a replica id"))?;

        Ok(Self::new(replica))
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

        // One the store does not hold is gone already, as whoever asks again finds it.
        let Some(left) = replicas.named(&self.replica) else {
            return Ok(Decided::new());
        };
        match left.state() {
            ReplicaState::Dormant(_) => {}
            ReplicaState::Anon | ReplicaState::Bound(_) => {
                return Err(Stopped::Refused(Refusal::NotDormant));
            }
        }

        let queued = [KeySet::replica(Table::OutboxEntry, left.handle())];
        let Some(queued) = Queue::read(reader, registry, &queued, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };
        let ended = queued.entries().iter();
        let ended: Vec<EndedEntry> =
            ended.filter_map(|entry| entry.ended(IntentEvent::Discard)).collect();

        for table in KeySet::whole_replica(left.handle()) {
            batch.delete(table);
        }
        batch.put(&device.letting_go(&[*left.replica()]));

        Ok(Decided::new().with_change(StoreChange::new().with_ended(&ended)))
    }
}
