use crate::{
    config::{ARRIVALS_PER_PRINCIPAL, ARRIVING_BYTES, ARRIVING_SHARE, WAITING_PER_PRINCIPAL},
    principal_key,
};
use ai_domain::{CallerId, Identity, StaticCode};
use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, futures::OwnedNotified};

pub struct Rates {
    windows: Mutex<Windows>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Window {
    Read,
    CallStart,
    Put,
}

type Hits = HashMap<(String, Window), VecDeque<Instant>>;

struct Windows {
    current: Hits,
    previous: Hits,
    rotated: Instant,
}

const MINUTE: Duration = Duration::from_secs(60);

impl Windows {
    fn due(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.rotated) >= MINUTE
    }
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            windows: Mutex::new(Windows {
                current: HashMap::new(),
                previous: HashMap::new(),
                rotated: Instant::now(),
            }),
        }
    }
}

impl Rates {
    pub fn allow(&self, principal: String, window: Window, limit: usize) -> bool {
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let Windows {
            current, previous, ..
        } = &mut *windows;
        let hits = match current.entry((principal, window)) {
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

    pub fn prune(&self, now: Instant) {
        let active = {
            let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
            if !windows.due(now) {
                return;
            }
            windows.current.len()
        };
        let fresh = HashMap::with_capacity(active);
        let retired = {
            let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
            if !windows.due(now) {
                return;
            }
            windows.rotated = now;
            let current = std::mem::replace(&mut windows.current, fresh);
            std::mem::replace(&mut windows.previous, current)
        };
        drop(retired);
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
    calls: HashMap<String, Claim>,
    waiting: usize,
    pictures: usize,
    bytes: usize,
}

#[derive(Clone, Copy)]
enum Seat {
    Waiting,
    Picture,
}

struct Claim {
    background: bool,
    released: Arc<Notify>,
}

pub enum Arrival {
    Entered(Ticket),
    Behind(Waiter),
    Full(StaticCode),
}

pub struct Ticket {
    lobby: Arc<Mutex<Lobby>>,
    principal: String,
    caller: String,
}

pub struct Waiter {
    pub released: OwnedNotified,
    _place: Place,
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
        let mut lobby = self.lobby.lock().unwrap_or_else(|e| e.into_inner());
        let arriving = lobby.principals.entry(principal.clone()).or_default();
        if let Some(claim) = arriving.calls.get(caller.as_str()) {
            if arriving.waiting >= WAITING_PER_PRINCIPAL {
                return Arrival::Full(StaticCode::WaitingFull);
            }
            let released = claim.released.clone().notified_owned();
            arriving.waiting += 1;
            return Arrival::Behind(Waiter {
                released,
                _place: self.place(principal, Seat::Waiting),
            });
        }
        let background = identity.background();
        if arriving
            .calls
            .values()
            .filter(|claim| claim.background == background)
            .count()
            >= ARRIVALS_PER_PRINCIPAL
        {
            return Arrival::Full(StaticCode::ArrivalsFull);
        }
        arriving.calls.insert(
            caller.as_str().to_owned(),
            Claim {
                background,
                released: Arc::new(Notify::new()),
            },
        );
        Arrival::Entered(Ticket {
            lobby: self.lobby.clone(),
            principal,
            caller: caller.as_str().to_owned(),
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
    if arriving.calls.is_empty()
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
        leave(&mut lobby, &self.principal, |arriving| {
            if let Some(claim) = arriving.calls.remove(&self.caller) {
                claim.released.notify_waiters();
            }
        });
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

    #[test]
    fn a_rotation_keeps_the_last_minute_of_hits_and_forgets_a_principal_idle_through_two() {
        let rates = Rates::default();
        let start = rates.windows.lock().unwrap().rotated;
        let busy = || rates.allow("account:busy".to_owned(), Window::Read, 3);
        assert_eq!([busy(), busy(), busy(), busy()], [true, true, true, false]);
        assert!(rates.allow("installation:idle".to_owned(), Window::Read, 3));
        rates.prune(start + MINUTE - Duration::from_millis(1));
        assert!(rates.windows.lock().unwrap().previous.is_empty());
        rates.prune(start + MINUTE);
        assert!(!busy());
        rates.prune(start + MINUTE + MINUTE / 2);
        rates.prune(start + 2 * MINUTE);
        let windows = rates.windows.lock().unwrap();
        assert!(windows.current.is_empty());
        assert_eq!(
            windows
                .previous
                .iter()
                .map(|(key, hits)| (key.clone(), hits.len()))
                .collect::<Vec<_>>(),
            [(("account:busy".to_owned(), Window::Read), 3)]
        );
        assert_eq!(windows.rotated, start + 2 * MINUTE);
    }
}
