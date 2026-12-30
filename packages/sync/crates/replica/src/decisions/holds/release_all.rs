use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::{ReplicaMeta, Replicas};
use crate::outcome::{Decided, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// Whoever uses the app leaves it: every hold ends at once, in every replica of the store, so that nothing waits on a timer no process keeps.
#[derive(Clone, Debug)]
pub struct ReleaseAll;

impl ReleaseAll {
    pub const NAME: &'static str = "releaseAll";

    // The arguments of the corpus's step, which are none.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let none = args.as_object().filter(|members| members.holds_only(&[]));
        none.map(|_| Self).ok_or(FrameFault::shape("args", "no argument"))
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

        let handles = replicas.metas().iter().map(ReplicaMeta::handle);
        let held: Vec<KeySet> =
            handles.map(|handle| KeySet::standing(handle, EntryState::Held.name())).collect();
        let Some(held) = Queue::read(reader, registry, &held, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        // The change speaks of the active replica alone, as every view does.
        let active = replicas.active().map(ReplicaMeta::handle);
        let mut change = StoreChange::new();
        for entry in held.entries() {
            let released = entry.clone().released();
            batch.put(&released);

            if Some(entry.handle()) == active {
                change = change.with_entry(entry.local_id());
            }
        }

        Ok(Decided::new().with_change(change))
    }
}
