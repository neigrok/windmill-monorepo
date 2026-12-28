use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::GestureId;

use crate::errors::BodyError;
use crate::model::cancellation_receipt::{CancellationReceipt, RedoUnit};
use crate::model::inverse_request::InverseRequest;
use crate::model::outbox_entry::LocalId;
use crate::model::reversible_act::ReversibleAct;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Key, Table};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// A replica's journal as one decision loaded it, whole: the acts opted into Undo, the inverse requests and the cancellations. It is what a product's stack still holds, so it is small, and it is read only by a decision that settles a request or moves the replica's work to another.
#[derive(Debug)]
pub struct Journal {
    acts: Vec<ReversibleAct>,
    requests: Vec<InverseRequest>,
    cancellations: Vec<CancellationReceipt>,
}

impl Journal {
    // The three tables of one replica, each as one range of keys; none where the slice lacks one of them.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<Option<Self>, BodyError> {
        let tables = [
            Table::ReversibleAct,
            Table::InverseRequest,
            Table::CancellationReceipt,
        ];
        let whole = tables.map(|table| Selection::new(KeySet::replica(table, handle)));
        let Some(bodies) = reader.select_all(&whole) else {
            return Ok(None);
        };
        let [acts, requests, cancellations] = bodies[..] else {
            unreachable!("three selections are answered by three lists of bodies");
        };

        let acts = acts.iter().map(|act| ReversibleAct::read(act, &[], registry));
        let requests = requests.iter().map(|request| InverseRequest::read(request, &[], registry));
        let cancellations = cancellations
            .iter()
            .map(|cancellation| CancellationReceipt::read(cancellation, &[], registry));

        Ok(Some(Self {
            acts: acts.collect::<Result<Vec<ReversibleAct>, BodyError>>()?,
            requests: requests.collect::<Result<Vec<InverseRequest>, BodyError>>()?,
            cancellations: cancellations
                .collect::<Result<Vec<CancellationReceipt>, BodyError>>()?,
        }))
    }

    // The journal in another replica, every record under the id it was made with.
    pub fn moved_to(self, handle: &Handle) -> Self {
        let acts = self.acts.into_iter().map(|act| act.moved_to(handle.clone()));
        let requests = self.requests.into_iter().map(|request| request.moved_to(handle.clone()));
        let cancellations = self.cancellations.into_iter();
        let cancellations = cancellations.map(|receipt| receipt.moved_to(handle.clone()));

        Self {
            acts: acts.collect(),
            requests: requests.collect(),
            cancellations: cancellations.collect(),
        }
    }

    // The journal with a request as a decision leaves it, in place of the one it holds under that id.
    pub fn with_request(mut self, request: InverseRequest) -> Self {
        self.requests.retain(|held| held.request_id() != request.request_id());
        self.requests.push(request);
        self
    }

    // What the journal keeps no longer, by its keys. A cancellation stays while the product's stack retains it or an unsettled request redoes it. An act stays while the stack retains it, while an unsettled request inverts it, or while a cancellation that stays waits on one of its entries.
    pub fn collected(&self) -> BTreeSet<Key> {
        let unsettled = self.requests.iter().filter(|request| !request.is_settled());
        let inverted: BTreeSet<&GestureId> = unsettled.map(InverseRequest::source_act_id).collect();

        let (kept, dropped): (Vec<&CancellationReceipt>, Vec<&CancellationReceipt>) =
            self.cancellations.iter().partition(|cancellation| {
                cancellation.retained() || inverted.contains(cancellation.inverse_act_id())
            });
        let units = kept.iter().flat_map(|cancellation| cancellation.units());
        let waited_on: Vec<&LocalId> = units.filter_map(RedoUnit::pending).collect();

        let dropped_acts = self.acts.iter().filter(|act| {
            let mut sources = act.sources().iter();
            let waited = sources.any(|source| waited_on.contains(&source.local_id()));
            !act.retained() && !inverted.contains(act.act_id()) && !waited
        });

        let dropped = dropped.into_iter().flat_map(Entity::keys);
        dropped.chain(dropped_acts.flat_map(Entity::keys)).collect()
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        for act in &self.acts {
            batch.put(act);
        }
        for request in &self.requests {
            batch.put(request);
        }
        for cancellation in &self.cancellations {
            batch.put(cancellation);
        }
    }
}
