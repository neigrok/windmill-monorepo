use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ProductName};

use crate::errors::BodyError;
use crate::model::cancellation_receipt::{CancellationReceipt, RedoUnit};
use crate::model::inverse_request::{InverseRequest, RestoreOperation};
use crate::model::outbox_entry::{EntryOutcome, LocalId, OutboxEntry};
use crate::model::references::RecordName;
use crate::model::reversible_act::ReversibleAct;
use crate::model::undo::WrittenRecords;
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

    // The keys of all it holds.
    pub fn keys(&self) -> BTreeSet<Key> {
        let acts = self.acts.iter().flat_map(Entity::keys);
        let requests = self.requests.iter().flat_map(Entity::keys);
        let cancellations = self.cancellations.iter().flat_map(Entity::keys);
        acts.chain(requests).chain(cancellations).collect()
    }

    // The journal once a product's work is discarded, whose entries ended with it: no value of the product's is left in it, and no record that held nothing else. A request it shared with another product stays, its slots there settled.
    pub fn without_product(
        self,
        registry: &Registry,
        product: &ProductName,
        ended: &[&LocalId],
    ) -> Self {
        // A request that settles by it lets go of what only that request kept.
        let acts = self.acts.into_iter().filter_map(|act| act.without_product(registry, product));
        let waiting = self.requests.iter().filter(|request| !request.is_settled()).count();
        let requests = self.requests.into_iter();
        let requests =
            requests.map(|request| request.with_ended(ended, EntryOutcome::Discarded.name()));
        let settled = Self {
            acts: acts.collect(),
            requests: requests.collect(),
            cancellations: self.cancellations,
        };
        let still_waiting = settled.requests.iter().filter(|request| !request.is_settled());
        let settled = match still_waiting.count() < waiting {
            true => settled.without_collected(),
            false => settled,
        };

        // A request without a slot redoes a cancellation, and goes with it.
        let undone = |cancellations: &[CancellationReceipt]| -> BTreeSet<GestureId> {
            cancellations.iter().map(|receipt| receipt.inverse_act_id().clone()).collect()
        };
        let stood = undone(&settled.cancellations);
        let cancellations = settled.cancellations.into_iter();
        let cancellations: Vec<CancellationReceipt> = cancellations
            .filter_map(|receipt| receipt.without_product(registry, product))
            .collect();
        let left = undone(&cancellations);

        let mut requests = settled.requests;
        requests.retain(|request| match request.has_slots() {
            true => !request.is_whole_of(registry, product),
            false => {
                let redone = request.inverse_act_id();
                left.contains(redone) || !stood.contains(redone)
            }
        });

        Self {
            acts: settled.acts,
            requests,
            cancellations,
        }
    }

    // The requests that wait for an answer still, by their ids.
    pub fn waiting(&self) -> BTreeSet<GestureId> {
        let waiting = self.requests.iter().filter(|request| !request.is_settled());
        waiting.map(|request| request.request_id().clone()).collect()
    }

    // The requests settled now of those named, which a decision names by what waited before it.
    pub fn settled_among(&self, waited: &BTreeSet<GestureId>) -> Vec<&InverseRequest> {
        let settled = self.requests.iter().filter(|request| request.is_settled());
        settled.filter(|request| waited.contains(request.request_id())).collect()
    }

    // The journal without what it keeps no longer.
    fn without_collected(mut self) -> Self {
        let collected = self.collected();
        self.acts.retain(|act| act.keys().iter().all(|key| !collected.contains(key)));
        self.cancellations
            .retain(|receipt| receipt.keys().iter().all(|key| !collected.contains(key)));
        self
    }

    // The records the server accepted writes of, as its acts' receipts say, beside those already known.
    pub fn accepted_records(&self, written: WrittenRecords) -> WrittenRecords {
        let sources = self.acts.iter().flat_map(|act| act.sources());
        let effects = sources.flat_map(|source| source.accepted_effects());
        let rows = effects.flat_map(|effect| effect.rows().iter().map(move |row| (effect, row)));

        rows.fold(written, |written, (effect, row)| {
            let name = RecordName::new(row.type_name(), row.id().clone());
            written.with_record(effect.scope(), name)
        })
    }

    // The journal as it joins a replica that wrote these records before it: its acts never read those writes, so nothing they planned to put back there stands. A request that waits counts it skipped.
    pub fn giving_up(self, written: &WrittenRecords) -> Self {
        let acts = self.acts.into_iter().map(|act| act.giving_up(written));
        let requests = self.requests.into_iter().map(|request| request.giving_up(written));

        Self {
            acts: acts.collect(),
            requests: requests.collect(),
            cancellations: self.cancellations,
        }
    }

    // An entry as it joins that replica with the journal: one whose slot gives something up draws what is left of its restore.
    pub fn joining(
        &self,
        registry: &Registry,
        written: &WrittenRecords,
        entry: OutboxEntry,
    ) -> OutboxEntry {
        let mut requests = self.requests.iter();
        let kept = requests.find_map(|request| request.projection(entry.local_id(), written));
        match kept {
            Some(kept) => RestoreOperation::projected(registry, &kept, entry),
            None => entry,
        }
    }

    // The journal once its replica's server is another one's restored state, by its epoch: what was read before the replica held any epoch belongs to the one it held, and what the server answered under another proves nothing.
    pub fn in_epoch(self, held: Option<&str>, epoch: &str, queued: &BTreeSet<String>) -> Self {
        let acts = self.acts.into_iter();
        let acts = acts.map(|act| act.bound_to(held).in_epoch(epoch, queued));
        let requests = self.requests.into_iter().map(|request| request.bound_to(held));
        let cancellations = self.cancellations.into_iter();
        let cancellations = cancellations.map(|cancellation| cancellation.bound_to(held));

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
