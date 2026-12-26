use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::GestureId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::journal::value::Journal;
use crate::model::device_row::DeviceRow;
use crate::model::inverse_request::InverseRequest;
use crate::model::outbox_entry::{EndedEntry, EntryOutcome, IntentEvent, LocalId};
use crate::model::replica_meta::Replicas;
use crate::model::reversible_act::ReversibleAct;
use crate::outcome::{Decided, DecidedAnswer, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::Table;
use crate::store::selection::KeySet;
use crate::store::slice::{Found, SliceReader};

// A gesture is taken back while every entry of it is still held: its entries end, what depends on them is folded silently, and the device rows its act journaled go back.
#[derive(Debug)]
pub struct Undo {
    gesture: GestureId,
}

impl Undo {
    pub const NAME: &'static str = "undo";

    pub fn new(gesture: GestureId) -> Self {
        Self { gesture }
    }

    // The arguments of the corpus's step: the gesture, by its id.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["gestureId"]));
        let members = members.ok_or(FrameFault::shape("args", "a gesture id and nothing else"))?;

        let gesture = members.get("gestureId").and_then(Json::as_str);
        let gesture = gesture.ok_or(FrameFault::shape("args.gestureId", "a gesture id"))?;

        Ok(Self::new(GestureId::new(gesture)))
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
        // Nothing is undone of a gesture the active replica holds no entry of, or one entry of which is no longer held; and a store of no active replica holds none.
        let not_undone = Decided::new().with_answer(DecidedAnswer::Done(false));
        let Some(active) = replicas.active() else {
            return Ok(not_undone);
        };
        let handle = active.handle();

        // The act the gesture journaled, where it opted into Undo, and the device rows it wrote, each read before any is judged.
        let journaled = match reader.find(&ReversibleAct::key(handle, &self.gesture)) {
            Found::Body(act) => Some(ReversibleAct::read(act, &[], registry)?.local().to_vec()),
            Found::Absent => Some(Vec::new()),
            Found::Lacking => None,
        };
        let rows: Vec<Found<'_>> = journaled
            .iter()
            .flatten()
            .map(|row| reader.find(&DeviceRow::key(handle, row.product(), row.key())))
            .collect();

        // The ending is planned over the gesture's entries and whatever depends on them. What depends on a dependent is found only once that one is read, so the queue is read again by what the ending names, until it names nothing unread.
        let mut named = vec![KeySet::gesture(Table::OutboxEntry, &self.gesture)];
        let ending = loop {
            let Some(queue) = Queue::read(reader, registry, &named)? else {
                return Err(Stopped::Lacking);
            };

            // A gesture id is one on the device, whichever replica holds it: the entries of another replica are not this gesture's to undo. An entry that is not held has no end by an Undo.
            let entries = queue.entries().iter().filter(|entry| entry.handle() == handle);
            let gesture = entries.filter(|entry| entry.local_id().gesture() == &self.gesture);
            let sources: Option<Vec<EndedEntry>> =
                gesture.map(|entry| entry.ended(IntentEvent::Undo)).collect();
            let Some(sources) = sources.filter(|sources| !sources.is_empty()) else {
                return Ok(not_undone);
            };

            let ending = Ending::new(registry, handle, &queue, &sources)?;
            let unread: Vec<KeySet> =
                ending.ranges().iter().filter(|range| !named.contains(range)).cloned().collect();
            if unread.is_empty() {
                break ending;
            }
            named.extend(unread);
        };
        let Some(journaled) = journaled else {
            return Err(Stopped::Lacking);
        };

        // Each inverse request a slot of which ended, by the id its entry names.
        let requests: Vec<Found<'_>> = ending
            .inverse_requests()
            .iter()
            .map(|request| reader.find(&InverseRequest::key(handle, request)))
            .collect();
        let lacking = rows.iter().chain(&requests).any(|found| *found == Found::Lacking);
        if lacking {
            return Err(Stopped::Lacking);
        }

        ending.offload(batch);
        let mut change = StoreChange::new().with_ended(ending.ended());
        for entry in ending.folded() {
            change = change.with_entry(entry.local_id());
        }
        for (scope, name) in ending.moved() {
            change = change.with_record(scope, name);
        }

        // A journaled row goes back to what it read before the act only where it still reads what the act left: a row written since is its writer's.
        let mut deleted_rows = BTreeSet::new();
        for (row, found) in journaled.iter().zip(rows) {
            let reads = match found {
                Found::Body(body) => DeviceRow::read(body, &[], registry)?.value().clone(),
                Found::Absent => Json::Null,
                Found::Lacking => unreachable!("a lacking key ended the evaluation above"),
            };
            if reads != *row.written() {
                continue;
            }

            change = change.with_row(row.product(), row.key());
            if *row.before() == Json::Null {
                deleted_rows.insert(DeviceRow::key(handle, row.product(), row.key()));
                continue;
            }
            let before = row.before().clone();
            batch.put(&DeviceRow::new(
                handle.clone(),
                registry,
                row.product(),
                row.key(),
                before,
            ));
        }
        if !deleted_rows.is_empty() {
            batch.delete(KeySet::keys(deleted_rows));
        }

        // A slot whose entry ended settles skipped, and a request whose last slot settled settles with it. An entry that names a request the store does not hold settles nothing.
        let ended: Vec<&LocalId> = ending.ended().iter().map(EndedEntry::local_id).collect();
        let mut settled = Vec::new();
        for found in requests {
            let request = match found {
                Found::Body(request) => InverseRequest::read(request, &[], registry)?,
                Found::Absent => continue,
                Found::Lacking => unreachable!("a lacking key ended the evaluation above"),
            };
            let waited = !request.is_settled();
            let request = request.with_ended(&ended, EntryOutcome::Undone.name());
            batch.put(&request);

            if waited && request.is_settled() {
                settled.push(request);
            }
        }

        // A request that settles lets the journal go of what only it kept: the journal is read whole for that, and for nothing else.
        if !settled.is_empty() {
            let Some(journal) = Journal::read(reader, registry, handle)? else {
                return Err(Stopped::Lacking);
            };
            let journal = settled.into_iter().fold(journal, Journal::with_request);

            let collected = journal.collected();
            if !collected.is_empty() {
                batch.delete(KeySet::keys(collected));
            }
        }

        Ok(Decided::new().with_change(change).with_answer(DecidedAnswer::Done(true)))
    }
}
