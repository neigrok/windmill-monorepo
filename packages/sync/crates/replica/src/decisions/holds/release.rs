use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::outbox_entry::{EntryState, LocalId, OutboxEntry};
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, DecidedAnswer, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The hold of one entry of the active replica ends before its deadline: the entry is ready to be sent, and its gesture is offered no Undo.
#[derive(Clone, Debug)]
pub struct Release {
    local_id: LocalId,
}

impl Release {
    pub const NAME: &'static str = "release";

    pub fn new(local_id: LocalId) -> Self {
        Self { local_id }
    }

    // The arguments of the corpus's step: the entry, by its local id.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["localId"]));
        let members = members.ok_or(FrameFault::shape("args", "a local id and nothing else"))?;

        let local_id = members.get("localId").and_then(Json::as_str).and_then(LocalId::parse);
        let local_id = local_id.ok_or(FrameFault::shape("args.localId", "a local id"))?;

        Ok(Self::new(local_id))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // An entry that is not held is not released, and neither is one the active replica does not hold, or a store has no active replica to hold.
        let not_held = Decided::new().with_answer(DecidedAnswer::Done(false));
        let Some(active) = replicas.active() else {
            return Ok(not_held);
        };

        let keys = OutboxEntry::keys(active.handle(), &self.local_id);
        let named = [KeySet::keys(keys.into())];
        let Some(queue) = Queue::read(reader, registry, &named, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };
        let held = queue.entries().first().filter(|entry| entry.state() == EntryState::Held);
        let Some(entry) = held else {
            return Ok(not_held);
        };

        let released = entry.clone().released();
        batch.put(&released);

        let change = StoreChange::new().with_entry(released.local_id());
        Ok(Decided::new().with_change(change).with_answer(DecidedAnswer::Done(true)))
    }
}
