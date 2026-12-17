#![cfg(test)]

mod builders;
mod calls;
mod claims;
mod commands;
mod concurrency;
mod cycles;
#[path = "../support/database.rs"]
mod database;
mod erasures;
mod faults;
mod findings;
mod guarded;
mod imports;
#[path = "../../../postgres/tests/support/measured.rs"]
mod measured;
mod product;
mod publication;
mod push_faults;
mod push_races;
mod pushes;
mod reads;
mod restores;
mod results;
mod round_trips;
mod strangers;
mod sweep_failures;
mod sweep_races;
#[path = "../support/swept.rs"]
mod swept;
mod watched;

use std::error::Error;
use std::sync::{Arc, Barrier, Mutex, PoisonError};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_conformance::families::sent::{SentIntent, Unanswered};
use sync_conformance::postgres::InPostgres;
use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::ServerState;
use sync_memory::store::{MemoryStore, MemoryWrite, finished};
use sync_postgres::migrate::migrate;
use sync_postgres::store::{PgStore, PgWrite};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_server::admission::bounds::Bounds;
use sync_server::admission::gates::Gates;
use sync_server::admission::result::Admitted;
use sync_server::engine::{Engine, EngineClock};
use sync_server::errors::BindingError;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Binding, Commands, Elsewhere, Origin, Projection, Rules};
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::watched::{Watch, WatchedStore, WatchedWrite};

// The engine over a watched store seeded with a probe state: in memory, or in a PostgreSQL database.
pub(crate) struct ProbeEngine<S, R, C, I, E, P, Rt> {
    engine: Engine<WatchedStore<S>, R, C, I, E, P, Rt>,
    wall: Arc<MemoryClock>,
    publisher: Arc<ProbePublisher>,
}

impl<S, R, C, I, E, P, Rt> ProbeEngine<S, R, C, I, E, P, Rt>
where
    S: Store,
    R: Rules<WatchedWrite<S::Write>>,
    C: Commands<WatchedWrite<S::Write>>,
    I: Inverses<WatchedWrite<S::Write>>,
    E: Elsewhere<WatchedWrite<S::Write>>,
    P: Projection<WatchedWrite<S::Write>>,
    Rt: Runtime,
{
    // Its wall clock stands at `now`, its server clock where the seeded state left it.
    pub(crate) fn over(
        store: WatchedStore<S>,
        clock: ServerClock,
        now: EpochMs,
        binding: Binding<R, C, I, E, P>,
        runtime: Rt,
    ) -> Result<Self, BindingError> {
        let wall = Arc::new(MemoryClock::new(now));
        let publisher = Arc::new(ProbePublisher::default());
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
        self.publisher.published.frames()
    }

    pub(crate) fn hold_next_publication(&self) -> Arc<HeldPublication> {
        self.publisher.hold_next()
    }
}

impl<R, C, I, E, P, Rt> ProbeEngine<MemoryStore<MemoryProbeTables>, R, C, I, E, P, Rt>
where
    R: Rules<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    C: Commands<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    I: Inverses<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    E: Elsewhere<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
    P: Projection<WatchedWrite<MemoryWrite<MemoryProbeTables>>>,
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
        let store = WatchedStore::new(seeded.into_store(), Arc::clone(watch));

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
    R: Rules<WatchedWrite<PgWrite>>,
    C: Commands<WatchedWrite<PgWrite>>,
    I: Inverses<WatchedWrite<PgWrite>>,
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
        InPostgres::fill(store.maintain().await?, &seeded.store().snapshot()?).await?;
        let store = WatchedStore::new(store, Arc::clone(watch));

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
        let clock = store.read().await?.find_clock_floor().await?.clock()?;
        let store = WatchedStore::new(store, Arc::clone(watch));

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

// Every frame the engine published, in order; the next publication can be held, as a slow socket would hold it.
#[derive(Default)]
struct ProbePublisher {
    published: MemoryPublisher,
    hold: Mutex<Option<Arc<HeldPublication>>>,
}

// A publication held at two meetings with the test: once it has arrived, and once the test releases it.
pub(crate) struct HeldPublication {
    arrival: Barrier,
    release: Barrier,
}

impl ProbePublisher {
    fn hold_next(&self) -> Arc<HeldPublication> {
        let publication = Arc::new(HeldPublication {
            arrival: Barrier::new(2),
            release: Barrier::new(2),
        });
        *self.hold.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&publication));

        publication
    }
}

impl Publisher for ProbePublisher {
    fn publish(&self, frames: &[Frame]) {
        let hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(publication) = hold {
            publication.arrival.wait();
            publication.release.wait();
        }

        self.published.publish(frames);
    }
}

impl HeldPublication {
    pub(crate) fn wait_arrival(&self) {
        self.arrival.wait();
    }

    pub(crate) fn release(&self) {
        self.release.wait();
    }
}
