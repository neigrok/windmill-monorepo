use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::errors::StampError;
use sync_core::id::AccountId;
use sync_core::limits::HELLO_RESPONSE_MAX_BYTES;
use sync_core::stamp::ServerStamp;

use crate::admission::bounds::Bounds;
use crate::admission::gates::Gates;
use crate::admission::join::Observed;
use crate::errors::{BindingError, OpenError};
use crate::hello::HelloAnswer;
use crate::ports::clock::{Clock, Entropy};
use crate::ports::product::Binding;
use crate::ports::publisher::Publisher;
use crate::ports::store::{Epoch, Store};

// The engine of one process: its store and held epoch, bound product, one clock, entropy, gates and runtime.
pub struct Engine<S, R, C, I, E, P, Rt> {
    store: ServedStore<S>,
    binding: Binding<R, C, I, E, P>,
    publisher: Arc<dyn Publisher>,
    runtime: Rt,
    clock: EngineClock,
    entropy: Arc<dyn Entropy>,
    gates: Gates,
    bounds: Bounds,
}

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // The store and the binding hold one registry, whichever loads, whose widest hello is within its bound.
    pub fn new(
        store: ServedStore<S>,
        binding: Binding<R, C, I, E, P>,
        clock: EngineClock,
        gates: Gates,
        entropy: Arc<dyn Entropy>,
        publisher: Arc<dyn Publisher>,
        runtime: Rt,
    ) -> Result<Self, BindingError> {
        let registry = store.store().registry();
        let bound = binding.registry();
        if registry.fingerprint() != bound.fingerprint() {
            return Err(BindingError::ForeignRegistry {
                store: registry.name().into(),
                foreign_registry: registry.fingerprint(),
                binding: bound.name().into(),
                registry: bound.fingerprint(),
            });
        }

        let widest_hello_bytes = HelloAnswer::widest(binding.registry()).bytes();
        if widest_hello_bytes > HELLO_RESPONSE_MAX_BYTES {
            return Err(BindingError::WideHello {
                registry: binding.registry().name().into(),
                widest: widest_hello_bytes,
            });
        }

        Ok(Self {
            store,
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

    pub fn store(&self) -> &S {
        self.store.store()
    }

    pub fn epoch(&self) -> &Epoch {
        self.store.epoch()
    }

    // A write of the account's under the epoch the engine holds, refused where the store holds another.
    pub async fn write(&self, account: &AccountId) -> Result<S::Write, OpenError> {
        self.store().write(account, self.epoch()).await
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

// The store an engine serves, with the epoch its composition read once it had the store's claim.
pub struct ServedStore<S> {
    store: S,
    epoch: Epoch,
}

impl<S> ServedStore<S> {
    pub fn new(store: S, epoch: Epoch) -> Self {
        Self { store, epoch }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }
}

// The process's one server clock and the serverNow it hands out, both forward only.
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

    // Observe what the pass could lose to, then tick once at the admission's `serverNow`.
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
