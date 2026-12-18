#![cfg(test)]

mod builders;
mod calls;
mod claims;
mod commands;
mod concurrency;
mod cycles;
#[path = "../support/database.rs"]
mod database;
mod discovery;
mod erasures;
mod faults;
mod findings;
mod guarded;
mod imports;
#[path = "../../../postgres/tests/support/measured.rs"]
mod measured;
mod probe_publisher;
mod product;
mod publication;
mod push_faults;
mod push_races;
mod pushes;
mod reads;
mod restores;
mod results;
mod round_trips;
mod standing_trees;
mod strangers;
mod sweep_failures;
mod sweep_races;
#[path = "../support/swept.rs"]
mod swept;
mod watched;

use std::error::Error;
use std::sync::Arc;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_conformance::families::sent::{SentIntent, Unanswered};
use sync_conformance::postgres::InPostgres;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::state::ServerState;
use sync_memory::store::{MemoryStore, MemoryWrite, finished};
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgStore, PgWrite};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_server::admission::bounds::Bounds;
use sync_server::admission::gates::Gates;
use sync_server::admission::result::Admitted;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::errors::BindingError;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Binding, Commands, Elsewhere, Origin, Projection, Rules};
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::probe_publisher::{HeldPublication, ProbePublisher};
use crate::watched::{Watch, WatchedProductStorage, WatchedStore};

// The engine over a watched store seeded with a probe state: in memory, or in a PostgreSQL database.
pub(crate) struct ProbeEngine<S, R, C, I, E, P, Rt> {
    engine: Engine<WatchedStore<S>, R, C, I, E, P, Rt>,
    wall: Arc<MemoryClock>,
    publisher: Arc<ProbePublisher>,
}

impl<S, R, C, I, E, P, Rt> ProbeEngine<S, R, C, I, E, P, Rt>
where
    S: Store,
    R: Rules<WatchedProductStorage<S::Write>>,
    C: Commands<WatchedProductStorage<S::Write>>,
    I: Inverses<WatchedProductStorage<S::Write>>,
    E: Elsewhere<WatchedProductStorage<S::Write>>,
    P: Projection<WatchedProductStorage<S::Write>>,
    Rt: Runtime,
{
    // Its wall clock stands at `now`, its server clock where the seeded state left it.
    pub(crate) fn over(
        store: ServedStore<WatchedStore<S>>,
        clock: ServerClock,
        now: EpochMs,
        binding: Binding<R, C, I, E, P>,
        runtime: Rt,
    ) -> Result<Self, BindingError> {
        let wall = Arc::new(MemoryClock::new(now));
        let publisher = Arc::new(ProbePublisher::new());
        let engine = Engine::new(
            store,
            binding,
            EngineClock::new(clock, Arc::clone(&wall) as Arc<dyn Clock>),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::clone(&publisher) as Arc<dyn Publisher>,
            runtime,
        )?;

        Ok(Self {
            engine,
            wall,
            publisher,
        })
    }

    pub(crate) async fn admit(
        &self,
        caller: &AccountId,
        origin: &Origin,
        intent: &Json,
    ) -> Result<Admitted, Unanswered> {
        SentIntent::new(caller, origin, intent).admit(&self.engine).await
    }

    pub(crate) fn with_bounds(self, bounds: Bounds) -> Self {
        Self {
            engine: self.engine.with_bounds(bounds),
            wall: self.wall,
            publisher: self.publisher,
        }
    }

    pub(crate) fn engine(&self) -> &Engine<WatchedStore<S>, R, C, I, E, P, Rt> {
        &self.engine
    }

    pub(crate) fn wall(&self) -> &MemoryClock {
        &self.wall
    }

    pub(crate) fn frames(&self) -> Vec<Frame> {
        self.publisher.frames()
    }

    pub(crate) fn hold_next_publication(&self) -> Arc<HeldPublication> {
        self.publisher.hold_next()
    }
}

impl<R, C, I, E, P, Rt> ProbeEngine<MemoryStore<MemoryProbeTables>, R, C, I, E, P, Rt>
where
    R: Rules<WatchedProductStorage<MemoryWrite<MemoryProbeTables>>>,
    C: Commands<WatchedProductStorage<MemoryWrite<MemoryProbeTables>>>,
    I: Inverses<WatchedProductStorage<MemoryWrite<MemoryProbeTables>>>,
    E: Elsewhere<WatchedProductStorage<MemoryWrite<MemoryProbeTables>>>,
    P: Projection<WatchedProductStorage<MemoryWrite<MemoryProbeTables>>>,
    Rt: Runtime,
{
    // In memory; the watch sees every store call.
    pub(crate) fn new(
        state: &str,
        now: EpochMs,
        watch: &Arc<Watch>,
        binding: Binding<R, C, I, E, P>,
        runtime: Rt,
    ) -> Result<Self, Box<dyn Error>> {
        let state = Json::parse(state.as_bytes())?;
        let seeded =
            ServerState::<MemoryProbeTables>::seeded(&state, Arc::clone(binding.registry()))?;
        let clock = *seeded.clock();
        let epoch = seeded.store().snapshot()?.meta().epoch().clone();
        let watched = WatchedStore::new(seeded.into_store(), Arc::clone(watch));
        let store = ServedStore::new(watched, epoch);

        Ok(Self::over(store, clock, now, binding, runtime)?)
    }

    // The engine's state as the corpus writes one: its store's tables and its clock.
    pub(crate) fn dumped(&self) -> Result<String, Box<dyn Error>> {
        let registry = Arc::clone(self.engine.binding().registry());
        let tables = self.engine.store().store().snapshot()?;
        let clock = self.engine.clock().current();
        let state = ServerState::new(MemoryStore::new(registry, tables), clock);
        Ok(state.dump()?.as_str().to_string())
    }
}

impl<R, C, I, E, P, Rt> ProbeEngine<PgStore, R, C, I, E, P, Rt>
where
    R: Rules<WatchedProductStorage<PgWrite>>,
    C: Commands<WatchedProductStorage<PgWrite>>,
    I: Inverses<WatchedProductStorage<PgWrite>>,
    E: Elsewhere<WatchedProductStorage<PgWrite>>,
    P: Projection<WatchedProductStorage<PgWrite>>,
    Rt: Runtime,
{
    // In the empty database `options` names, migrated and seeded in one commit; the watch sees every call.
    pub(crate) async fn in_postgres(
        options: PgConnectOptions,
        state: &str,
        now: EpochMs,
        watch: &Arc<Watch>,
        binding: Binding<R, C, I, E, P>,
        runtime: Rt,
    ) -> Result<Self, Box<dyn Error>> {
        let registry = Arc::clone(binding.registry());
        let store = PgStore::new(options, PgPoolOptions::new(), registry);
        migrate(store.pool()).await?;
        MIGRATOR.run(store.pool()).await?;

        let state = Json::parse(state.as_bytes())?;
        let registry = Arc::clone(binding.registry());
        let seeded = ServerState::<MemoryProbeTables>::seeded(&state, registry)?;
        let clock = *seeded.clock();
        let tables = seeded.store().snapshot()?;
        let epoch = tables.meta().epoch().clone();
        InPostgres::fill(store.maintain().await?, &tables).await?;
        let store = ServedStore::new(WatchedStore::new(store, Arc::clone(watch)), epoch);

        Ok(Self::over(store, clock, now, binding, runtime)?)
    }

    // Over the database `options` names, seeded before: another process, or the first one restarted. One
    // whose trips are counted takes a single connection, on which its every statement is prepared once.
    pub(crate) async fn beside(
        options: PgConnectOptions,
        pool: PgPoolOptions,
        now: EpochMs,
        watch: &Arc<Watch>,
        binding: Binding<R, C, I, E, P>,
        runtime: Rt,
    ) -> Result<Self, Box<dyn Error>> {
        let registry = Arc::clone(binding.registry());
        let store = PgStore::new(options, pool, registry);
        let mut started = store.read().await?;
        let clock = started.find_clock_floor().await?.clock()?;
        let epoch = started.find_epoch().await?;
        let store = ServedStore::new(WatchedStore::new(store, Arc::clone(watch)), epoch);

        Ok(Self::over(store, clock, now, binding, runtime)?)
    }

    // As the memory engine's: the state its database and its clock hold.
    pub(crate) async fn dumped(&self) -> Result<String, Box<dyn Error>> {
        let registry = Arc::clone(self.engine.binding().registry());
        let tables = InPostgres::read::<MemoryProbeTables>(self.engine.store().store()).await?;
        let clock = self.engine.clock().current();
        let state = ServerState::new(MemoryStore::new(registry, tables), clock);
        Ok(state.dump()?.as_str().to_string())
    }
}
