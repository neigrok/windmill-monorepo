use std::collections::BTreeSet;

use sync_core::id::{GestureId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::model::outbox_entry::EntryState;
use crate::model::references::RecordName;
use crate::queue::value::Queue;
use crate::store::key::Handle;

// A gesture whoever uses the app may still take back, as one scope shows it: every entry of it is held, and one of them draws there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoOffer {
    gesture: GestureId,
    release_at: u64,
    records: Vec<RecordName>,
}

impl UndoOffer {
    pub fn gesture(&self) -> &GestureId {
        &self.gesture
    }

    // The device time the hold of its first entry ends at, which the offer is shown until.
    pub fn release_at(&self) -> u64 {
        self.release_at
    }

    // The records its entries name in the scope, each as often as an entry names it.
    pub fn records(&self) -> &[RecordName] {
        &self.records
    }

    pub fn to_json(&self) -> Json {
        let records = self.records.iter().map(|name| {
            let record =
                ObjectBuilder::new().str("t", name.type_name()).json("id", name.id().to_json());
            record.object()
        });

        ObjectBuilder::new()
            .str("id", self.gesture.as_str())
            .count("releaseAt", self.release_at)
            .json("records", Json::Array(records.collect()))
            .object()
    }
}

// The gestures one scope offers an Undo of, in the order they were committed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UndoOffers {
    offers: Vec<UndoOffer>,
}

impl UndoOffers {
    // The offers of one replica's scope, over a queue that holds every entry of each gesture a held entry of the replica belongs to. One entry released withdraws its gesture's offer, whichever scope that entry draws in.
    pub fn new(handle: &Handle, scope: &ScopeRef, queue: &Queue) -> Self {
        // A gesture id is one on the device, whichever replica holds it: the entries of another replica are no part of this one's gesture.
        let entries = || queue.entries().iter().filter(|entry| entry.handle() == handle);
        let released: BTreeSet<&GestureId> = entries()
            .filter(|entry| entry.state() != EntryState::Held)
            .map(|entry| entry.local_id().gesture())
            .collect();

        let mut offers: Vec<UndoOffer> = Vec::new();
        for entry in entries() {
            let gesture = entry.local_id().gesture();
            let offered = entry.offered(scope).filter(|_| !released.contains(gesture));
            let Some(records) = offered else {
                continue;
            };
            let records = records.into_iter().cloned();

            match offers.iter_mut().find(|offer| offer.gesture == *gesture) {
                Some(offer) => offer.records.extend(records),
                None => offers.push(UndoOffer {
                    gesture: gesture.clone(),
                    release_at: entry.release_at(),
                    records: records.collect(),
                }),
            }
        }

        Self { offers }
    }

    pub fn offers(&self) -> &[UndoOffer] {
        &self.offers
    }

    pub fn canonical(&self) -> Canonical {
        let offers = self.offers.iter().map(UndoOffer::to_json);
        Canonical::new(&Json::Array(offers.collect()))
    }
}
