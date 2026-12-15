#![cfg(test)]

mod builders;
mod calls;
mod concurrency;
mod cycles;
#[path = "../support/database.rs"]
mod database;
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

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_conformance::postgres::PgServerState;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, RequestId};
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::ServerState;
use sync_memory::store::{MemoryStore, MemoryWrite};
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgStore, PgWrite};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_server::admission::result::Admitted;
use sync_server::engine::Engine;
use sync_server::errors::{AdmitError, CallError};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::clock::Clock;
use sync_server::ports::product::{Binding, Commands, Elsewhere, Origin, Projection, Rules};
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::watched::{Watch, WatchedStore, WatchedWrite};

// Why the engine gave an intent no answer, by its origin.
#[derive(Debug, PartialEq)]
pub(crate) enum Unanswered {
    Replica(AdmitError),
    Server(CallError),
}

// The engine over a watched store seeded with a probe state: in memory, or in a PostgreSQL database.
pub(crate) struct ProbeEngine<S, R, C, E, P, Rt> {
    engine: Engine<WatchedStore<S>, R, C, E, P, Rt>,
    wall: Arc<MemoryClock>,
    publisher: Arc<MemoryPublisher>,
}

impl<S, R, C, E, P, Rt> ProbeEngine<S, R, C, E, P, Rt>
where
    S: Store,
    R: Rules<WatchedWrite<S::Write>>,
    C: Commands<WatchedWrite<S::Write>>,
    E: Elsewhere<WatchedWrite<S::Write>>,
    P: Projection<WatchedWrite<S::Write>>,
    Rt: Runtime,
{
    // Its wall clock stands at `now`, its server clock where the seeded state left it.
    pub(crate) fn over(
        store: WatchedStore<S>,
        clock: ServerClock,
        now: EpochMs,
        binding: Binding<R, C, E, P>,
        runtime: Rt,
    ) -> Self {
        let wall = Arc::new(MemoryClock::new(now));
        let publisher = Arc::new(MemoryPublisher::new());
        let engine = Engine::new(
            store,
            binding,
            clock,
            Arc::clone(&wall) as Arc<dyn Clock>,
            Arc::new(MemoryEntropy::new()),
            Arc::clone(&publisher) as Arc<dyn Publisher>,
            runtime,
        );
        Self {
            engine,
            wall,
            publisher,
        }
    }

    // One intent from its origin: a replica's at the serverNow read for it, the server's as a call of one.
    pub(crate) async fn admit(
        &self,
        caller: &AccountId,
        origin: &Origin,
        intent: &Json,
    ) -> Result<Admitted, Unanswered> {
        match origin {
            Origin::Replica { replica, n } => {
                let server_now = self.engine.clock().server_now();
                let admitted = self.engine.admit(caller, replica, *n, intent, server_now).await;
                admitted.map_err(Unanswered::Replica)
            }
            Origin::Server { request } => {
                let request = request.as_ref().map(RequestId::as_str);
                let admits = InOrder::new(FixedIntent::new(intent));
                let called = self.engine.call(caller, request, "admit", intent, &admits).await;
                called.map_err(Unanswered::Server)
            }
        }
    }

    pub(crate) fn engine(&self) -> &Engine<WatchedStore<S>, R, C, E, P, Rt> {
        &self.engine
    }

    pub(crate) fn wall(&self) -> &MemoryClock {
        &self.wall
    }

    pub(crate) fn frames(&self) -> Vec<Frame> {
        self.publisher.frames()
    }
}

impl<R, C, E, P, Rt> ProbeEngine<MemoryStore<MemoryProbeTables>, R, C, E, P, Rt>
where
    R: Rules<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    C: Commands<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    E: Elsewhere<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    P: Projection<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    Rt: Runtime,
{
    // In memory; the watch sees every store call.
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

        Ok(Self::over(store, *seeded.clock(), now, binding, runtime))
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

impl<R, C, E, P, Rt> ProbeEngine<PgStore, R, C, E, P, Rt>
where
    R: Rules<WatchedWrite<PgWrite>>,
    C: Commands<WatchedWrite<PgWrite>>,
    E: Elsewhere<WatchedWrite<PgWrite>>,
    P: Projection<WatchedWrite<PgWrite>>,
    Rt: Runtime,
{
    // In the empty database `options` names, migrated and seeded in one commit; the watch sees every call.
    pub(crate) async fn in_postgres(
        options: PgConnectOptions,
        state: &str,
        now: EpochMs,
        watch: &Arc<Watch>,
        binding: Binding<R, C, E, P>,
        runtime: Rt,
    ) -> Result<Self, Box<dyn Error>> {
        let registry = Arc::clone(binding.registry());
        let store = PgStore::new(options, PgPoolOptions::new(), Arc::clone(&registry));
        migrate(store.pool()).await?;
        MIGRATOR.run(store.pool()).await?;

        let state = Json::parse(state.as_bytes())?;
        let seeded = PgServerState::<MemoryProbeTables>::seeded(&state, registry, &store).await?;
        let clock = *seeded.clock();
        let store = WatchedStore::new(store, Arc::clone(watch));

        Ok(Self::over(store, clock, now, binding, runtime))
    }

    // Over the database `options` names, seeded before: another process, or the first one restarted.
    pub(crate) async fn beside(
        options: PgConnectOptions,
        now: EpochMs,
        watch: &Arc<Watch>,
        binding: Binding<R, C, E, P>,
        runtime: Rt,
    ) -> Result<Self, Box<dyn Error>> {
        let registry = Arc::clone(binding.registry());
        let store = PgStore::new(options, PgPoolOptions::new(), registry);
        let clock = store.read().await?.find_clock_floor().await?.clock()?;
        let store = WatchedStore::new(store, Arc::clone(watch));

        Ok(Self::over(store, clock, now, binding, runtime))
    }

    // The database's state as the corpus writes one.
    pub(crate) async fn dumped_postgres(&self) -> Result<String, Box<dyn Error>> {
        let registry = Arc::clone(self.engine.binding().registry());
        let store = self.engine.store().store();
        let clock = self.engine.clock().current();
        let state = PgServerState::new(registry, store, clock, MemoryProbeTables::default());
        Ok(state.dump().await?.as_str().to_string())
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
