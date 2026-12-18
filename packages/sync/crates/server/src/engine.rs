use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::errors::StampError;
use sync_core::stamp::ServerStamp;

use crate::admission::bounds::Bounds;
use crate::admission::gates::Gates;
use crate::admission::join::Observed;
use crate::errors::{BindingError, StoreFault};
use crate::ports::clock::{Clock, Entropy};
use crate::ports::product::Binding;
use crate::ports::publisher::Publisher;
use crate::ports::store::{Epoch, ReadTransaction, Store};

// The engine of one process: its store and held epoch, bound product, one clock, entropy, gates and runtime.
pub struct Engine<S, R, C, I, E, P, Rt> {
    store: S,
    epoch: OnceLock<Epoch>,
    binding: Binding<R, C, I, E, P>,
    publisher: Arc<dyn Publisher>,
    runtime: Rt,
    clock: EngineClock,
    entropy: Arc<dyn Entropy>,
    gates: Gates,
    bounds: Bounds,
}

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // The store and the binding hold one load of the registry, which names the types of both.
    pub fn new(
        store: S,
        binding: Binding<R, C, I, E, P>,
        clock: EngineClock,
        gates: Gates,
        entropy: Arc<dyn Entropy>,
        publisher: Arc<dyn Publisher>,
        runtime: Rt,
    ) -> Result<Self, BindingError> {
        if !Arc::ptr_eq(store.registry(), binding.registry()) {
            return Err(BindingError::ForeignRegistry {
                store: store.registry().name().into(),
                binding: binding.registry().name().into(),
            });
        }

        Ok(Self {
            store,
            epoch: OnceLock::new(),
            binding,
            publisher,
            runtime,
            clock,
            entropy,
            gates,
            bounds: Bounds::new(),
        })
    }

    // The bounds a test shrinks; every other engine holds the law's.
    pub fn with_bounds(self, bounds: Bounds) -> Self {
        Self { bounds, ..self }
    }

    // The epoch its service read as it started, held from the start; each write proves it as any other.
    pub fn with_epoch(self, epoch: Epoch) -> Self {
        Self {
            epoch: OnceLock::from(epoch),
            ..self
        }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    // The store's epoch as first read, held for the engine's life: each write proves the store still holds it.
    pub async fn epoch(&self) -> Result<&Epoch, StoreFault> {
        if let Some(epoch) = self.epoch.get() {
            return Ok(epoch);
        }

        let stored = self.store.read().await?.find_epoch().await?;
        Ok(self.epoch.get_or_init(|| stored))
    }

    pub fn binding(&self) -> &Binding<R, C, I, E, P> {
        &self.binding
    }

    pub fn publisher(&self) -> &dyn Publisher {
        &*self.publisher
    }

    pub fn runtime(&self) -> &Rt {
        &self.runtime
    }

    pub fn clock(&self) -> &EngineClock {
        &self.clock
    }

    pub fn entropy(&self) -> &dyn Entropy {
        &*self.entropy
    }

    pub fn gates(&self) -> &Gates {
        &self.gates
    }

    pub fn bounds(&self) -> Bounds {
        self.bounds
    }
}

// R-10 and §10.2: the process's one server clock and the serverNow it hands out, both forward only.
pub struct EngineClock {
    wall: Arc<dyn Clock>,
    state: Mutex<ClockState>,
}

// The clock as the last tick left it, and the greatest serverNow handed out so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockState {
    clock: ServerClock,
    server_now: EpochMs,
}

impl ClockState {
    pub fn new(clock: ServerClock, server_now: EpochMs) -> Self {
        Self { clock, server_now }
    }

    pub fn clock(&self) -> ServerClock {
        self.clock
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }
}

impl EngineClock {
    // `clock` is the one the store's `ClockFloor` seeds, or the one a corpus state names.
    pub fn new(clock: ServerClock, wall: Arc<dyn Clock>) -> Self {
        Self {
            wall,
            state: Mutex::new(ClockState::new(clock, EpochMs::ZERO)),
        }
    }

    pub fn current(&self) -> ServerClock {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).clock()
    }

    // A request's serverNow, read once: the wall clock, never behind one handed out before.
    pub fn server_now(&self) -> EpochMs {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let server_now = self.wall.now().max(state.server_now());
        *state = ClockState::new(state.clock(), server_now);
        server_now
    }

    // §10.3: observe what the pass could lose to, then tick once at the admission's `serverNow`.
    pub fn mint(
        &self,
        observed: &Observed,
        server_now: EpochMs,
    ) -> Result<ServerStamp, StampError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);

        let mut clock = state.clock();
        for stamp in observed.stamps() {
            clock.observe(stamp);
        }
        let stamp = clock.tick(server_now)?;

        *state = ClockState::new(clock, state.server_now());
        Ok(stamp)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName};
    use sync_core::json::Json;

    use super::*;
    use crate::admission::working::Working;
    use crate::admission::{identity, shape};
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, ScopeHead};

    struct SteppedWall {
        now: Mutex<EpochMs>,
    }

    impl SteppedWall {
        fn new(now: EpochMs) -> Self {
            Self {
                now: Mutex::new(now),
            }
        }

        fn set(&self, now: EpochMs) {
            *self.now.lock().unwrap() = now;
        }
    }

    impl Clock for SteppedWall {
        fn now(&self) -> EpochMs {
            *self.now.lock().unwrap()
        }
    }

    #[test]
    fn server_now_and_minted_stamps_stay_put_when_the_wall_steps_back() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let later = EpochMs::new(2_000).unwrap();
        let earlier = EpochMs::new(1_000).unwrap();

        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let origin = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &origin, &intent, later).unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let working = Working::new(&john, intent, later).with_locked(vec![HeldScope::new(
            head,
            LockMode::NoKeyUpdate,
            false,
        )]);
        let identified = identity::apply(&working).unwrap();
        let working = working.with_identified(identified);
        let observed = Observed::new(&working).unwrap();

        let wall = Arc::new(SteppedWall::new(later));
        let clock = EngineClock::new(
            ServerClock::new(500, 0).unwrap(),
            Arc::clone(&wall) as Arc<dyn Clock>,
        );
        let first_now = clock.server_now();
        wall.set(earlier);
        let second_now = clock.server_now();

        let first = clock.mint(&observed, second_now).unwrap();
        let second = clock.mint(&observed, earlier).unwrap();

        let stamps = [first, second].map(|minted| minted.stamp().to_json());
        let expected = ["2000:0:srv", "2000:1:srv"].map(|stamp| Json::String(stamp.into()));
        assert_eq!([first_now, second_now], [later, later]);
        assert_eq!(stamps, expected);
        assert_eq!(clock.current(), ServerClock::new(2_000, 1).unwrap());
    }
}
