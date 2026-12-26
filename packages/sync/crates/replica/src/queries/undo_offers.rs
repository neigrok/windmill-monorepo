use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ScopeRef};
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::Replicas;
use crate::outcome::Answer;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::key::Table;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;
use crate::views::undo_offers::UndoOffers;

// The gestures of the active replica that one scope offers an Undo of.
#[derive(Debug)]
pub struct UndoOffersQuery {
    scope: ScopeRef,
}

impl UndoOffersQuery {
    pub const NAME: &'static str = "undoOffers";

    pub fn new(scope: ScopeRef) -> Self {
        Self { scope }
    }

    // Its one argument is the scope whoever observes it shows.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["scope"]));
        let members = members.ok_or(FrameFault::shape("args", "a scope and nothing else"))?;

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        Ok(Self::new(scope))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds nothing to take back.
        let Some(active) = replicas.active() else {
            return Ok(Answer::UndoOffers(UndoOffers::default()));
        };
        let handle = active.handle();

        // An offer stands on held entries, which are few: a hold lasts seconds. Whatever else their gestures queued is then read by the gestures' ids, since one entry released withdraws its gesture's offer.
        let held = KeySet::standing(handle, EntryState::Held.name());
        let Some(held) = Queue::read(reader, registry, &[held], &Ending::none())? else {
            return Err(Stopped::Lacking);
        };
        let held: BTreeSet<&GestureId> =
            held.entries().iter().map(|entry| entry.local_id().gesture()).collect();
        let gestures: Vec<KeySet> =
            held.iter().map(|gesture| KeySet::gesture(Table::OutboxEntry, gesture)).collect();
        let Some(queue) = Queue::read(reader, registry, &gestures, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        Ok(Answer::UndoOffers(UndoOffers::new(
            handle,
            &self.scope,
            &queue,
        )))
    }
}
