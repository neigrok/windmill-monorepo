use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::model::replica_meta::{ReplicaMeta, Replicas};
use crate::outcome::{Decided, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The timer of the holds fires: each hold whose deadline has come by the device's clock ends, in every replica of the store. A timer may fire late or early, so the deadline is read again here and never taken from the timer.
#[derive(Clone, Debug)]
pub struct ReleaseDue {
    moment: ClockReading,
}

impl ReleaseDue {
    pub const NAME: &'static str = "releaseDue";

    pub fn new(moment: ClockReading) -> Self {
        Self { moment }
    }

    // The arguments of the corpus's step, which are none: the device's clock is what its host read.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let moment = given.take_moment()?;
        let none = args.as_object().filter(|members| members.holds_only(&[]));
        none.map(|_| Self::new(moment)).ok_or(FrameFault::shape("args", "no argument"))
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

        let now = self.moment.wall();
        let handles = replicas.metas().iter().map(ReplicaMeta::handle);
        let due: Vec<KeySet> = handles.map(|handle| KeySet::due(handle, now)).collect();
        let Some(due) = Queue::read(reader, registry, &due, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        // The change speaks of the active replica alone, as every view does.
        let active = replicas.active().map(ReplicaMeta::handle);
        let mut change = StoreChange::new();
        for entry in due.entries() {
            let released = entry.clone().released();
            batch.put(&released);

            if Some(entry.handle()) == active {
                change = change.with_entry(entry.local_id());
            }
        }

        Ok(Decided::new().with_change(change))
    }
}
