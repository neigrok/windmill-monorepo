use sync_core::declarations::registry::Registry;

use crate::errors::Stopped;
use crate::lineage::kept_notices::KeptNotices;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::key::Table;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// Whether an account that signed out left changes here that its service may not have: those nobody answered, and those that were refused and nobody dismissed. They wait for its return, and nobody else sees them. What a product's device rows hold is no change yet, and is not told of.
#[derive(Debug)]
pub struct KeptWorkQuery;

impl KeptWorkQuery {
    pub const NAME: &'static str = "keptWork";
}

impl TypedQuery for KeptWorkQuery {
    type Answer = bool;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // A change names nothing of a replica that is not the active one, so an observer asks again at every change.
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
        let left = replicas.metas().iter().filter(|replica| match replica.state() {
            ReplicaState::Dormant(_) => true,
            ReplicaState::Anon | ReplicaState::Bound(_) => false,
        });

        for replica in left {
            let queued = [KeySet::replica(Table::OutboxEntry, replica.handle())];
            let queued = Queue::read(reader, registry, &queued, &Ending::none())?;
            let refused = KeptNotices::read(reader, registry, replica.handle())?;
            let (Some(queued), Some(refused)) = (queued, refused) else {
                return Err(Stopped::Lacking);
            };

            if !queued.entries().is_empty() || !refused.undismissed().is_empty() {
                return Ok(true);
            }
        }

        Ok(false)
    }
}
