use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::GestureId;

use crate::errors::BodyError;
use crate::journal::value::Journal;
use crate::model::inverse_request::InverseRequest;
use crate::model::outbox_entry::{EntryOutcome, LocalId};
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Key};
use crate::store::selection::KeySet;
use crate::store::slice::{Found, SliceReader};

// The slots of inverse requests whose entries left the outbox without a result, as a decision that ended those entries leaves them. A slot whose entry ended settles skipped, by the outcome its entry ended with. A request whose last slot settled settles with it, and the journal lets go of what only that request kept.
#[derive(Debug)]
pub struct EndedSlots {
    requests: Vec<InverseRequest>,
    // Those of them that settled by it.
    settled: Vec<InverseRequest>,
    collected: BTreeSet<Key>,
}

impl EndedSlots {
    // What a slice holds of them; none where it lacks a body. Two levels: the requests the ended entries name, by their ids, then the journal whole where one of them settles, which is read for that and for nothing else. An entry that names a request the store does not hold settles nothing.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        named: &BTreeSet<GestureId>,
        ended: &[&LocalId],
        outcome: EntryOutcome,
    ) -> Result<Option<Self>, BodyError> {
        let named = named.iter().map(|request| InverseRequest::key(handle, request));
        let found: Vec<Found<'_>> = named.map(|key| reader.find(&key)).collect();
        if found.contains(&Found::Lacking) {
            return Ok(None);
        }

        let mut requests = Vec::new();
        let mut settled = Vec::new();
        for found in found {
            let request = match found {
                Found::Body(request) => InverseRequest::read(request, &[], registry)?,
                Found::Absent => continue,
                Found::Lacking => unreachable!("a lacking key ended the reading above"),
            };
            let waited = !request.is_settled();
            let request = request.with_ended(ended, outcome.name());

            if waited && request.is_settled() {
                settled.push(request.clone());
            }
            requests.push(request);
        }

        if settled.is_empty() {
            return Ok(Some(Self {
                requests,
                settled,
                collected: BTreeSet::new(),
            }));
        }
        let Some(journal) = Journal::read(reader, registry, handle)? else {
            return Ok(None);
        };
        let journal = settled.iter().cloned().fold(journal, Journal::with_request);

        Ok(Some(Self {
            requests,
            settled,
            collected: journal.collected(),
        }))
    }

    // The requests that waited and wait no longer, each of which its decision tells of once.
    pub fn settled(&self) -> Vec<&InverseRequest> {
        self.settled.iter().collect()
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        for request in &self.requests {
            batch.put(request);
        }
        if !self.collected.is_empty() {
            batch.delete(KeySet::keys(self.collected.clone()));
        }
    }
}
