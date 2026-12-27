use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use sync_replica::instance::presence::Presence;

// The journal of a phone: its pages, over a store of their own.
pub struct Journal {
    store: ProductStore,
}

impl Journal {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/journal/sync/journal.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Journal, StoreError> {
        let store = ProductStore::new(place, "journal", Journal::REGISTRY, presence)?;

        Ok(Journal { store })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }
}
