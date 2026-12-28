use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ReplicaId};
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::lineage::signed_out_work::RecordCount;
use crate::model::outbox_entry::OutboxEntry;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::key::Table;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// How many records the queue of one replica creates or changes in a product, by type, held entries among them: what a screen says of the work made signed out before a sign-in asks of it.
#[derive(Debug)]
pub struct AnonCountQuery {
    replica: ReplicaId,
    product: ProductName,
}

impl AnonCountQuery {
    pub const NAME: &'static str = "anonCount";

    pub fn new(replica: ReplicaId, product: ProductName) -> Self {
        Self { replica, product }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["product", "replica"]));
        let no_members = "a replica and a product, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let replica = members.get("replica").and_then(Json::as_str);
        let replica = replica.and_then(|replica| ReplicaId::new(replica).ok());
        let replica = replica.ok_or(FrameFault::shape("args.replica", "a replica id"))?;
        let product = members.get("product").and_then(Json::as_str);
        let product = product.and_then(|product| ProductName::new(product).ok());
        let product = product.ok_or(FrameFault::shape("args.product", "a product"))?;

        Ok(Self::new(replica, product))
    }
}

impl TypedQuery for AnonCountQuery {
    type Answer = RecordCount;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        // A change names nothing of a replica that is not the active one, so an observer of one asks again at every change.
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
        let Some(replica) = replicas.named(&self.replica) else {
            return Ok(RecordCount::new(&[]));
        };

        let queued = [KeySet::replica(Table::OutboxEntry, replica.handle())];
        let Some(queued) = Queue::read(reader, registry, &queued, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };
        let entries = queued.entries().iter();
        let entries: Vec<&OutboxEntry> =
            entries.filter(|entry| registry.owns(&self.product, entry.intent().scope())).collect();

        Ok(RecordCount::new(&entries))
    }
}
