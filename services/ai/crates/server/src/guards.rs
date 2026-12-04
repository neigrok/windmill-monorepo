use crate::{
    config::{ARRIVALS_PER_PRINCIPAL, ARRIVING_BYTES, WAITING_PER_PRINCIPAL},
    principal_key,
};
use ai_domain::{CallerId, Identity, StaticCode};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, futures::OwnedNotified};

pub struct Rates {
    windows: Mutex<Windows>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Window {
    Read,
    CallStart,
    Put,
}

struct Windows {
    hits: HashMap<(String, Window), VecDeque<Instant>>,
    swept: Instant,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            windows: Mutex::new(Windows {
                hits: HashMap::new(),
                swept: Instant::now(),
            }),
        }
    }
}

impl Rates {
    pub fn allow(&self, principal: String, window: Window, limit: usize) -> bool {
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let minute = Duration::from_secs(60);
        if windows.swept.elapsed() >= minute {
            windows
                .hits
                .retain(|_, hits| hits.back().is_some_and(|at| at.elapsed() < minute));
            windows.swept = Instant::now();
        }
        let hits = windows.hits.entry((principal, window)).or_default();
        while hits.front().is_some_and(|at| at.elapsed() >= minute) {
            hits.pop_front();
        }
        if hits.len() >= limit {
            return false;
        }
        hits.push_back(Instant::now());
        true
    }
}

type ArrivingPrincipals = HashMap<String, Arriving>;

pub struct Arrivals {
    principals: Arc<Mutex<ArrivingPrincipals>>,
    bytes: Arc<Semaphore>,
}

#[derive(Default)]
struct Arriving {
    calls: HashMap<String, Claim>,
    waiting: usize,
    pictures: usize,
}

#[derive(Clone, Copy)]
enum Seat {
    Waiting,
    Picture,
}

impl Arriving {
    fn seats(&mut self, seat: Seat) -> &mut usize {
        match seat {
            Seat::Waiting => &mut self.waiting,
            Seat::Picture => &mut self.pictures,
        }
    }

    fn is_empty(&self) -> bool {
        self.calls.is_empty() && self.waiting == 0 && self.pictures == 0
    }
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
    principals: Arc<Mutex<ArrivingPrincipals>>,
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
    principals: Arc<Mutex<ArrivingPrincipals>>,
    principal: String,
    seat: Seat,
}

impl Default for Arrivals {
    fn default() -> Self {
        Self {
            principals: Arc::default(),
            bytes: Arc::new(Semaphore::new(ARRIVING_BYTES.div_ceil(1024))),
        }
    }
}

impl Arrivals {
    pub fn enter(&self, identity: &Identity, caller: &CallerId) -> Arrival {
        let principal = principal_key(&identity.principal);
        let mut principals = self.principals.lock().unwrap_or_else(|e| e.into_inner());
        let arriving = principals.entry(principal.clone()).or_default();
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
            principals: self.principals.clone(),
            principal,
            caller: caller.as_str().to_owned(),
        })
    }

    pub fn upload(&self, identity: &Identity) -> Result<Upload, StaticCode> {
        let principal = principal_key(&identity.principal);
        let mut principals = self.principals.lock().unwrap_or_else(|e| e.into_inner());
        let arriving = principals.entry(principal.clone()).or_default();
        if arriving.pictures >= ARRIVALS_PER_PRINCIPAL {
            return Err(StaticCode::ArrivalsFull);
        }
        arriving.pictures += 1;
        Ok(Upload {
            _place: self.place(principal, Seat::Picture),
        })
    }

    fn place(&self, principal: String, seat: Seat) -> Place {
        Place {
            principals: self.principals.clone(),
            principal,
            seat,
        }
    }

    pub fn reserve(
        &self,
        declared: Option<u64>,
        limit: usize,
    ) -> Result<OwnedSemaphorePermit, StaticCode> {
        let bytes = declared.map_or(limit, |length| length.min(limit as u64) as usize);
        let kibibytes =
            u32::try_from(bytes.div_ceil(1024).max(1)).map_err(|_| StaticCode::TooLarge)?;
        self.bytes
            .clone()
            .try_acquire_many_owned(kibibytes)
            .map_err(|_| StaticCode::BodiesFull)
    }
}

fn leave(principals: &mut ArrivingPrincipals, principal: &str, depart: impl FnOnce(&mut Arriving)) {
    let Some(arriving) = principals.get_mut(principal) else {
        return;
    };
    depart(arriving);
    if arriving.is_empty() {
        principals.remove(principal);
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut principals = self.principals.lock().unwrap_or_else(|e| e.into_inner());
        leave(&mut principals, &self.principal, |arriving| {
            if let Some(claim) = arriving.calls.remove(&self.caller) {
                claim.released.notify_waiters();
            }
        });
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut principals = self.principals.lock().unwrap_or_else(|e| e.into_inner());
        leave(&mut principals, &self.principal, |arriving| {
            *arriving.seats(self.seat) -= 1;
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
