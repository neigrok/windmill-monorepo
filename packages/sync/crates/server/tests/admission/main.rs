mod concurrency;
mod faults;
mod product;
mod publication;
mod results;
mod round_trips;
mod watched;

use std::error::Error;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::ServerState;
use sync_memory::store::{MemoryStore, MemoryWrite};
use sync_probe::memory::MemoryProbeTables;
use sync_server::admission::result::Admitted;
use sync_server::engine::Engine;
use sync_server::errors::AdmitError;
use sync_server::ports::product::{Binding, Commands, Elsewhere, Origin, Projection, Rules};
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::runtime::Runtime;

use crate::watched::{Watch, WatchedStore, WatchedWrite};

// The engine over the watched memory store, seeded with a probe state.
pub(crate) struct ProbeEngine<R, C, E, P, Rt> {
    engine: Engine<WatchedStore<MemoryStore<MemoryProbeTables>>, R, C, E, P, Rt>,
    publisher: Arc<MemoryPublisher>,
}

impl<R, C, E, P, Rt> ProbeEngine<R, C, E, P, Rt>
where
    R: Rules<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    C: Commands<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    E: Elsewhere<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    P: Projection<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    Rt: Runtime,
{
    // Its wall clock stands at `now`; the watch sees every store call.
    pub(crate) fn new(
        state: &str,
        now: EpochMs,
        watch: &Arc<Watch>,
        binding: Binding<R, C, E, P>,
        runtime: Rt,
    ) -> Result<Self, Box<dyn Error>> {
        let state = Json::parse(state.as_bytes())?;
        let seeded =
            ServerState::<MemoryProbeTables>::seeded(&state, Arc::clone(binding.registry()))?;
        let store = MemoryStore::new(seeded.store().snapshot()?);
        let store = WatchedStore::new(store, Arc::clone(watch));

        let wall = Arc::new(MemoryClock::new(now));
        let publisher = Arc::new(MemoryPublisher::new());
        let clock = *seeded.clock();
        let engine = Engine::new(
            store,
            binding,
            clock,
            wall,
            Arc::clone(&publisher) as Arc<dyn Publisher>,
            runtime,
        );
        Ok(Self { engine, publisher })
    }

    // One request: its serverNow read once, then the admission at it.
    pub(crate) async fn admit(
        &self,
        caller: &AccountId,
        origin: &Origin,
        intent: &Json,
    ) -> Result<Admitted, AdmitError> {
        let server_now = self.engine.clock().server_now();
        self.engine.admit(caller, origin, intent, server_now).await
    }

    pub(crate) fn engine(
        &self,
    ) -> &Engine<WatchedStore<MemoryStore<MemoryProbeTables>>, R, C, E, P, Rt> {
        &self.engine
    }

    pub(crate) fn frames(&self) -> Vec<Frame> {
        self.publisher.frames()
    }

    // The engine's state as the corpus writes one: its store's tables and its clock.
    pub(crate) fn dumped(&self) -> Result<String, Box<dyn Error>> {
        let registry = Arc::clone(self.engine.binding().registry());
        let tables = self.engine.store().store().snapshot()?;
        let clock = self.engine.clock().current();
        let state = ServerState::new(registry, MemoryStore::new(tables), clock);
        Ok(state.dump()?.as_str().to_string())
    }
}

// A future over the memory store, ready when first polled.
pub(crate) fn finished<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    match pin!(future).poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => unreachable!("an admission over the memory store is ready when polled"),
    }
}
