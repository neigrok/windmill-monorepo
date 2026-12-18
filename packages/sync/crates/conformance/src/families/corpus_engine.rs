use std::sync::Arc;

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::json::Json;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::{ServerState, StateObject};
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::bounds::Bounds;
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::live::hub::LiveHub;
use sync_server::ports::clock::Clock;
use sync_server::ports::product::Binding;
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::runtimes::InlineRuntime;

use crate::corpus::Vector;
use crate::families::cut_store::CutStore;
use crate::stores::CorpusStore;

// What a corpus server publishes to: the hub its devices are live on, beside the record of every frame.
pub struct RecordedHub {
    hub: Arc<LiveHub>,
    record: MemoryPublisher,
}

impl RecordedHub {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            hub: Arc::new(LiveHub::new(clock)),
            record: MemoryPublisher::new(),
        }
    }

    pub fn hub(&self) -> &Arc<LiveHub> {
        &self.hub
    }

    pub fn frames(&self) -> Vec<Frame> {
        self.record.frames()
    }
}

impl Publisher for RecordedHub {
    fn publish(&self, frames: &[Frame]) {
        self.record.publish(frames);
        self.hub.publish(frames);
    }
}

// The probe's engine over a state seeded into a corpus store, its commits cut where a vector says.
pub struct CorpusEngine<'c, C: CorpusStore<MemoryProbeTables>, R, Cm, I> {
    stores: &'c C,
    engine: Engine<CutStore<C::Store>, R, Cm, I, ProbeElsewhere, ProbeProjection, InlineRuntime>,
    wall: Arc<MemoryClock>,
    publisher: Arc<RecordedHub>,
}

impl<'c, C: CorpusStore<MemoryProbeTables>>
    CorpusEngine<'c, C, ProbeRules, ProbeCommands, ProbeInverses>
{
    // The probe as it is bound, with nothing planned beside it.
    pub async fn probe(stores: &'c C, state: &Json, now: EpochMs) -> Result<Self, StateError> {
        let probe = ProbeBinding::new().map_err(|error| {
            let reason = error.to_string().into();
            StateError::new("registry", StateFault::Product(reason))
        })?;

        Self::new(stores, state, probe.into_binding(), now).await
    }
}

impl<'c, C: CorpusStore<MemoryProbeTables>, R, Cm, I> CorpusEngine<'c, C, R, Cm, I> {
    pub async fn new(
        stores: &'c C,
        state: &Json,
        binding: Binding<R, Cm, I, ProbeElsewhere, ProbeProjection>,
        now: EpochMs,
    ) -> Result<Self, StateError> {
        let seeded = ServerState::seeded(state, Arc::clone(binding.registry()))?;
        let clock = *seeded.clock();
        let epoch = seeded.store().snapshot()?.meta().epoch().clone();
        let store = stores.seed(seeded).await?;

        let wall = Arc::new(MemoryClock::new(now));
        let publisher = Arc::new(RecordedHub::new(Arc::clone(&wall) as Arc<dyn Clock>));
        let engine = Engine::new(
            ServedStore::new(CutStore::new(store, Arc::clone(&wall)), epoch),
            binding,
            EngineClock::new(clock, Arc::clone(&wall) as Arc<dyn Clock>),
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::clone(&publisher) as Arc<dyn Publisher>,
            InlineRuntime::new(),
        );
        let Ok(engine) = engine else {
            unreachable!("the store is seeded under the binding's own registry");
        };

        Ok(Self {
            stores,
            engine,
            wall,
            publisher,
        })
    }

    // The bounds of an admission a vector shrinks.
    pub fn with_bounds(self, bounds: Bounds) -> Self {
        Self {
            engine: self.engine.with_bounds(bounds),
            ..self
        }
    }

    pub fn engine(
        &self,
    ) -> &Engine<CutStore<C::Store>, R, Cm, I, ProbeElsewhere, ProbeProjection, InlineRuntime> {
        &self.engine
    }

    pub fn wall(&self) -> &MemoryClock {
        &self.wall
    }

    pub fn hub(&self) -> &Arc<LiveHub> {
        self.publisher.hub()
    }

    pub fn frames(&self) -> Vec<Frame> {
        self.publisher.frames()
    }

    // After an admission that stopped, the clock the vector expects, if it stands there or later.
    pub fn clock_after(&self, vector: &Vector, stopped: bool) -> ServerClock {
        let current = self.engine.clock().current();
        if !stopped {
            return current;
        }

        let expected = vector.expect().get("state").and_then(|state| state.get("clock"));
        let expected = expected.and_then(|clock| {
            let clock = StateObject::new("expect.state.clock", clock).ok()?;
            ServerState::<MemoryProbeTables>::decode_clock(clock).ok()
        });
        match expected {
            Some(expected)
                if (current.ms(), current.counter()) >= (expected.ms(), expected.counter()) =>
            {
                expected
            }
            Some(_) | None => current,
        }
    }

    // Everything its store holds, beside its clock at `clock`.
    pub async fn state(
        &self,
        clock: ServerClock,
    ) -> Result<ServerState<MemoryProbeTables>, StateError> {
        self.stores.state(self.engine.store().store(), clock).await
    }

    // Everything its store holds, beside its clock at `clock`, read alone.
    pub async fn read_state(
        &self,
        clock: ServerClock,
    ) -> Result<ServerState<MemoryProbeTables>, StateError> {
        self.stores.read_state(self.engine.store().store(), clock).await
    }
}
