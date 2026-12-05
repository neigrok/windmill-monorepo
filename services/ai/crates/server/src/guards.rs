use crate::{
    config::{ARRIVALS_PER_PRINCIPAL, ARRIVING_BYTES, ARRIVING_SHARE, WAITING_PER_PRINCIPAL},
    principal_key,
};
use ai_domain::{CallerId, Identity, StaticCode};
use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
    future::Future,
    hash::{BuildHasher, RandomState},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, futures::OwnedNotified};

pub struct Rates {
    shards: [Mutex<Shard>; RATE_SHARDS],
    spread: RandomState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Window {
    Read,
    CallStart,
    Put,
}

type Hits = HashMap<(String, Window), VecDeque<Instant>>;

struct Shard {
    current: Hits,
    previous: Hits,
    rotated: Instant,
}

const MINUTE: Duration = Duration::from_secs(60);
const RATE_SHARDS: usize = 64;

impl Shard {
    fn due(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.rotated) >= MINUTE
    }
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            shards: std::array::from_fn(|_| {
                Mutex::new(Shard {
                    current: HashMap::new(),
                    previous: HashMap::new(),
                    rotated: Instant::now(),
                })
            }),
            spread: RandomState::new(),
        }
    }
}

impl Rates {
    pub fn allow(&self, principal: String, window: Window, limit: usize) -> bool {
        let key = (principal, window);
        let mut shard = self.shards[self.spread.hash_one(&key) as usize % RATE_SHARDS]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let Shard {
            current, previous, ..
        } = &mut *shard;
        let hits = match current.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let carried = previous.remove(entry.key()).unwrap_or_default();
                entry.insert(carried)
            }
        };
        while hits
            .front()
            .is_some_and(|at| now.duration_since(*at) >= MINUTE)
        {
            hits.pop_front();
        }
        if hits.len() >= limit {
            return false;
        }
        hits.push_back(now);
        true
    }

    pub fn prune(&self) {
        for shard in &self.shards {
            let active = {
                let shard = shard.lock().unwrap_or_else(|e| e.into_inner());
                if !shard.due(Instant::now()) {
                    continue;
                }
                shard.current.len()
            };
            let fresh = HashMap::with_capacity(active);
            let retired = {
                let mut shard = shard.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                if !shard.due(now) {
                    continue;
                }
                shard.rotated = now;
                let current = std::mem::replace(&mut shard.current, fresh);
                std::mem::replace(&mut shard.previous, current)
            };
            drop(retired);
        }
    }
}

#[derive(Default)]
pub struct Arrivals {
    lobby: Arc<Mutex<Lobby>>,
}

#[derive(Default)]
struct Lobby {
    principals: HashMap<String, Arriving>,
    bytes: usize,
}

#[derive(Default)]
struct Arriving {
    claimed: HashMap<String, Arc<Notify>>,
    arrivals: usize,
    background_arrivals: usize,
    waiting: usize,
    pictures: usize,
    bytes: usize,
}

impl Arriving {
    fn arrivals_of(&mut self, background: bool) -> &mut usize {
        if background {
            return &mut self.background_arrivals;
        }
        &mut self.arrivals
    }
}

#[derive(Clone, Copy)]
enum Seat {
    Waiting,
    Picture,
}

pub enum Arrival {
    Entered(Ticket),
    Behind(Waiter),
    Full(StaticCode),
}

pub struct Ticket {
    lobby: Arc<Mutex<Lobby>>,
    principal: String,
    background: bool,
    under: Vec<String>,
    caller: String,
    released: Arc<Notify>,
}

pub struct Waiter {
    released: Pin<Box<OwnedNotified>>,
    _place: Place,
}

impl Future for Waiter {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        self.released.as_mut().poll(context)
    }
}

pub struct Upload {
    _place: Place,
}

struct Place {
    lobby: Arc<Mutex<Lobby>>,
    principal: String,
    seat: Seat,
}

pub struct Intake {
    lobby: Arc<Mutex<Lobby>>,
    principal: String,
    bytes: usize,
}

impl Arrivals {
    pub fn enter(&self, identity: &Identity, caller: &CallerId) -> Arrival {
        let principal = principal_key(&identity.principal);
        let under: Vec<String> = identity
            .named_principals()
            .iter()
            .map(principal_key)
            .collect();
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        let held = under.iter().find_map(|key| {
            lobby
                .principals
                .get(key)
                .and_then(|arriving| arriving.claimed.get(caller.as_str()))
                .cloned()
        });
        let background = identity.background();
        let arriving = lobby.principals.entry(principal.clone()).or_default();
        if let Some(held) = held {
            if arriving.waiting >= WAITING_PER_PRINCIPAL {
                return Arrival::Full(StaticCode::WaitingFull);
            }
            arriving.waiting += 1;
            return Arrival::Behind(Waiter {
                released: Box::pin(held.notified_owned()),
                _place: self.place(principal, Seat::Waiting),
            });
        }
        if *arriving.arrivals_of(background) >= ARRIVALS_PER_PRINCIPAL {
            return Arrival::Full(StaticCode::ArrivalsFull);
        }
        *arriving.arrivals_of(background) += 1;
        let released = Arc::new(Notify::new());
        for key in &under {
            lobby
                .principals
                .entry(key.clone())
                .or_default()
                .claimed
                .insert(caller.as_str().to_owned(), released.clone());
        }
        Arrival::Entered(Ticket {
            lobby: self.lobby.clone(),
            principal,
            background,
            under,
            caller: caller.as_str().to_owned(),
            released,
        })
    }

    pub fn upload(&self, identity: &Identity) -> Result<Upload, StaticCode> {
        let principal = principal_key(&identity.principal);
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        let arriving = lobby.principals.entry(principal.clone()).or_default();
        if arriving.pictures >= ARRIVALS_PER_PRINCIPAL {
            return Err(StaticCode::ArrivalsFull);
        }
        arriving.pictures += 1;
        Ok(Upload {
            _place: self.place(principal, Seat::Picture),
        })
    }

    pub fn intake(&self, identity: &Identity) -> Intake {
        Intake {
            lobby: self.lobby.clone(),
            principal: principal_key(&identity.principal),
            bytes: 0,
        }
    }

    fn place(&self, principal: String, seat: Seat) -> Place {
        Place {
            lobby: self.lobby.clone(),
            principal,
            seat,
        }
    }
}

impl Intake {
    pub fn take(&mut self, bytes: usize) -> Result<(), StaticCode> {
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        let spent = lobby.bytes + bytes > ARRIVING_BYTES;
        let arriving = lobby.principals.entry(self.principal.clone()).or_default();
        if arriving.bytes + bytes > ARRIVING_SHARE {
            return Err(StaticCode::ShareFull);
        }
        if spent {
            return Err(StaticCode::BodiesFull);
        }
        arriving.bytes += bytes;
        lobby.bytes += bytes;
        self.bytes += bytes;
        Ok(())
    }
}

fn leave(lobby: &mut Lobby, principal: &str, depart: impl FnOnce(&mut Arriving)) {
    let Some(arriving) = lobby.principals.get_mut(principal) else {
        return;
    };
    depart(arriving);
    if arriving.claimed.is_empty()
        && arriving.arrivals == 0
        && arriving.background_arrivals == 0
        && arriving.waiting == 0
        && arriving.pictures == 0
        && arriving.bytes == 0
    {
        lobby.principals.remove(principal);
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        for key in &self.under {
            leave(&mut lobby, key, |arriving| {
                arriving.claimed.remove(&self.caller);
            });
        }
        leave(&mut lobby, &self.principal, |arriving| {
            *arriving.arrivals_of(self.background) -= 1
        });
        self.released.notify_waiters();
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        leave(&mut lobby, &self.principal, |arriving| match self.seat {
            Seat::Waiting => arriving.waiting -= 1,
            Seat::Picture => arriving.pictures -= 1,
        });
    }
}

impl Drop for Intake {
    fn drop(&mut self) {
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        lobby.bytes -= self.bytes;
        leave(&mut lobby, &self.principal, |arriving| {
            arriving.bytes -= self.bytes
        });
    }
}

pub struct Refusals {
    counts: Mutex<HashMap<(&'static str, Option<&'static str>), u64>>,
}
impl Default for Refusals {
    fn default() -> Self {
        Self {
            counts: Mutex::new(HashMap::new()),
        }
    }
}
impl Refusals {
    pub fn count(&self, code: &'static str, reason: Option<&'static str>) {
        *self
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((code, reason))
            .or_default() += 1;
    }
    pub fn count_code(&self, code: StaticCode) -> bool {
        let counted = matches!(code.wire(), StaticCode::Busy | StaticCode::RateLimited);
        if counted {
            self.count(code.wire().as_str(), code.reason());
        }
        counted
    }
    pub fn flush(&self) {
        for ((code, reason), count) in self
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
        {
            tracing::info!(
                operation = "request.refused",
                code,
                reason,
                count,
                "refusals"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_domain::{Client, Plan, Principal};
    use futures_util::FutureExt;

    fn pass(principal: Principal, installation: Option<&str>) -> Identity {
        Identity {
            principal,
            plan: Plan::None,
            owner_grant: false,
            installation: installation.map(str::to_owned),
            client: Client::Ios,
        }
    }

    fn call(name: &str) -> CallerId {
        CallerId::new(format!("lobby_claim_{name:0>12}")).unwrap()
    }

    fn arrival(arrival: &Arrival) -> &'static str {
        match arrival {
            Arrival::Entered(_) => "entered",
            Arrival::Behind(_) => "behind",
            Arrival::Full(code) => code.as_str(),
        }
    }

    #[test]
    fn an_account_naming_its_installation_claims_a_call_id_under_both_and_releases_both() {
        let arrivals = Arrivals::default();
        let account = pass(Principal::Account("account".into()), Some("device"));
        let device = pass(Principal::Installation("device".into()), None);
        let other_device = pass(Principal::Installation("other-device".into()), None);
        let bare_account = pass(Principal::Account("account".into()), None);
        let claim = arrivals.enter(&account, &call("one"));
        let behind = [
            arrivals.enter(&device, &call("one")),
            arrivals.enter(&bare_account, &call("one")),
            arrivals.enter(&account, &call("one")),
        ];
        let beside = [
            arrivals.enter(&other_device, &call("one")),
            arrivals.enter(&device, &call("two")),
            arrivals.enter(&account, &call("three")),
        ];
        assert_eq!(
            (
                arrival(&claim),
                behind.each_ref().map(arrival),
                beside.each_ref().map(arrival)
            ),
            (
                "entered",
                ["behind", "behind", "behind"],
                ["entered", "entered", "entered"]
            )
        );
        drop(beside);
        drop(claim);
        let released = behind.map(|waiting| match waiting {
            Arrival::Behind(waiter) => waiter.now_or_never().is_some(),
            _ => false,
        });
        let device_again = arrivals.enter(&device, &call("one"));
        let device_claim = arrival(&device_again);
        drop(device_again);
        assert_eq!(
            (
                released,
                device_claim,
                arrivals.lobby.lock().unwrap().principals.len()
            ),
            ([true, true, true], "entered", 0)
        );
    }

    #[test]
    fn a_pass_naming_an_installation_bound_to_another_account_holds_its_call_id_until_it_ends() {
        let arrivals = Arrivals::default();
        let stranger = pass(Principal::Account("stranger".into()), Some("owners-device"));
        let owner = pass(Principal::Account("owner".into()), Some("owners-device"));
        let held = arrivals.enter(&stranger, &call("one"));
        let owners = arrivals.enter(&owner, &call("one"));
        let states = [arrival(&held), arrival(&owners)];
        drop(held);
        let released = match owners {
            Arrival::Behind(waiter) => waiter.now_or_never().is_some(),
            _ => false,
        };
        assert_eq!(
            (
                states,
                released,
                arrivals.lobby.lock().unwrap().principals.len()
            ),
            (["entered", "behind"], true, 0)
        );
    }

    #[test]
    fn a_claim_under_two_keys_counts_once_against_the_principal_that_brings_it() {
        let arrivals = Arrivals::default();
        let account = pass(Principal::Account("account".into()), Some("device"));
        let device = pass(Principal::Installation("device".into()), None);
        let mut held = (0..ARRIVALS_PER_PRINCIPAL)
            .map(|n| arrivals.enter(&account, &call(&format!("account{n}"))))
            .collect::<Vec<_>>();
        let account_full = arrivals.enter(&account, &call("account_more"));
        held.extend(
            (0..ARRIVALS_PER_PRINCIPAL)
                .map(|n| arrivals.enter(&device, &call(&format!("device{n}")))),
        );
        let waiting = (0..=WAITING_PER_PRINCIPAL)
            .map(|_| arrivals.enter(&account, &call("device0")))
            .collect::<Vec<_>>();
        let device_waits = arrivals.enter(&device, &call("account0"));
        assert_eq!(
            (
                held.iter().map(arrival).collect::<Vec<_>>(),
                arrival(&account_full),
                waiting.iter().map(arrival).collect::<Vec<_>>(),
                arrival(&device_waits),
            ),
            (
                vec!["entered"; 2 * ARRIVALS_PER_PRINCIPAL],
                "arrivals_full",
                [vec!["behind"; WAITING_PER_PRINCIPAL], vec!["waiting_full"]].concat(),
                "behind",
            )
        );
        drop((held, account_full, waiting, device_waits));
        assert!(arrivals.lobby.lock().unwrap().principals.is_empty());
    }

    fn age(rates: &Rates, by: Duration) {
        for shard in &rates.shards {
            let mut shard = shard.lock().unwrap();
            let Shard {
                current,
                previous,
                rotated,
            } = &mut *shard;
            *rotated -= by;
            for at in current.values_mut().chain(previous.values_mut()).flatten() {
                *at -= by;
            }
        }
    }

    fn held(rates: &Rates, generation: fn(&Shard) -> &Hits) -> Vec<(String, usize)> {
        let mut held: Vec<_> = rates
            .shards
            .iter()
            .flat_map(|shard| {
                let shard = shard.lock().unwrap();
                generation(&shard)
                    .iter()
                    .map(|((key, _), hits)| (key.clone(), hits.len()))
                    .collect::<Vec<_>>()
            })
            .collect();
        held.sort();
        held
    }

    #[test]
    fn a_rotation_keeps_the_last_minute_of_hits_and_forgets_a_principal_idle_through_two() {
        let rates = Rates::default();
        age(&rates, Duration::from_secs(50));
        let busy = || rates.allow("account:busy".to_owned(), Window::Read, 3);
        assert_eq!([busy(), busy(), busy(), busy()], [true, true, true, false]);
        assert!(rates.allow("installation:idle".to_owned(), Window::Read, 3));
        age(&rates, Duration::from_secs(9));
        rates.prune();
        assert_eq!(
            held(&rates, |shard| &shard.current),
            [("account:busy".into(), 3), ("installation:idle".into(), 1)],
            "a minute has not passed since the counters were made"
        );
        assert_eq!(held(&rates, |shard| &shard.previous), []);
        age(&rates, Duration::from_secs(1));
        rates.prune();
        assert!(!busy(), "hits ten seconds old are carried over a rotation");
        age(&rates, MINUTE);
        rates.prune();
        assert_eq!(held(&rates, |shard| &shard.current), []);
        assert_eq!(
            held(&rates, |shard| &shard.previous),
            [("account:busy".into(), 3)],
            "a principal idle through two rotations is forgotten"
        );
    }

    #[test]
    fn hits_a_rotation_retires_are_a_minute_old_before_the_next_rotation_can_drop_them() {
        let rates = Rates::default();
        age(&rates, 2 * MINUTE);
        let busy = || rates.allow("account:busy".to_owned(), Window::CallStart, 3);
        assert_eq!([busy(), busy(), busy(), busy()], [true, true, true, false]);
        for principal in 0..20_000 {
            assert!(rates.allow(format!("installation:{principal}"), Window::Read, 120));
        }
        rates.prune();
        for shard in &rates.shards {
            let shard = shard.lock().unwrap();
            assert!(shard.current.is_empty());
            assert!(
                shard
                    .previous
                    .values()
                    .flatten()
                    .all(|at| *at <= shard.rotated),
                "a retired hit is newer than its rotation, so the next one drops it early"
            );
        }
        assert!(!busy());
    }
}
