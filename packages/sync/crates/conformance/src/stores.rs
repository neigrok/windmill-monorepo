use std::future::Future;
use std::sync::Arc;

use sync_core::clock::ServerClock;
use sync_memory::errors::StateError;
use sync_memory::state::{ProductSection, ServerState};
use sync_memory::store::MemoryStore;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::CorpusError;

// A store the corpus runs over: the codec, the engine and the comparison are the same for each.
pub trait CorpusStore<P: ProductSection> {
    type Store: Store;

    // A store holding the state's tables and nothing else.
    fn seed(
        &self,
        state: ServerState<P>,
    ) -> impl Future<Output = Result<Self::Store, StoreFault>> + Send;

    // Everything the store holds, beside the clock of the engine over it, once its dump has seeded the store
    // again and the store holds the same.
    fn state(
        &self,
        store: &Self::Store,
        clock: ServerClock,
    ) -> impl Future<Output = Result<ServerState<P>, StateError>> + Send;

    // Everything the store holds, beside the clock of the engine over it, read alone: nothing is written.
    fn read_state(
        &self,
        store: &Self::Store,
        clock: ServerClock,
    ) -> impl Future<Output = Result<ServerState<P>, StateError>> + Send;

    // The statements the stores it seeded have sent since it was last asked: none where none are sent.
    fn take_statements(&self) -> impl Future<Output = Result<usize, CorpusError>> + Send;
}

// The memory store, which is its tables.
pub struct InMemory;

impl<P: ProductSection> CorpusStore<P> for InMemory {
    type Store = MemoryStore<P>;

    async fn seed(&self, state: ServerState<P>) -> Result<MemoryStore<P>, StoreFault> {
        Ok(state.into_store())
    }

    async fn state(
        &self,
        store: &MemoryStore<P>,
        clock: ServerClock,
    ) -> Result<ServerState<P>, StateError> {
        let held = MemoryStore::new(Arc::clone(store.registry()), store.snapshot()?);
        Ok(ServerState::new(held, clock))
    }

    async fn read_state(
        &self,
        store: &MemoryStore<P>,
        clock: ServerClock,
    ) -> Result<ServerState<P>, StateError> {
        self.state(store, clock).await
    }

    async fn take_statements(&self) -> Result<usize, CorpusError> {
        Ok(0)
    }
}
