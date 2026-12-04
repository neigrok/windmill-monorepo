use crate::principal_key;
use ai_domain::{CallerId, Identity};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, futures::OwnedNotified};

pub struct Rates {
    entries: Mutex<HashMap<(String, bool), VecDeque<Instant>>>,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl Rates {
    pub fn allow(&self, principal: String, start: bool, limit: usize) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let window = Duration::from_secs(60);
        entries.retain(|_, hits| {
            while hits.front().is_some_and(|at| at.elapsed() >= window) {
                hits.pop_front();
            }
            !hits.is_empty()
        });
        let hits = entries.entry((principal, start)).or_default();
        if hits.len() >= limit {
            return false;
        }
        hits.push_back(Instant::now());
        true
    }
}

type ArrivingCalls = HashMap<String, HashMap<String, Claim>>;

#[derive(Default)]
pub struct Arrivals {
    principals: Arc<Mutex<ArrivingCalls>>,
}

struct Claim {
    background: bool,
    released: Arc<Notify>,
}

pub enum Arrival {
    Entered(Ticket),
    Behind(OwnedNotified),
    Full,
}

pub struct Ticket {
    principals: Arc<Mutex<ArrivingCalls>>,
    principal: String,
    caller: String,
}

impl Arrivals {
    pub fn enter(&self, identity: &Identity, caller: &CallerId, limit: usize) -> Arrival {
        let principal = principal_key(&identity.principal);
        let mut principals = self.principals.lock().unwrap_or_else(|e| e.into_inner());
        let arriving = principals.entry(principal.clone()).or_default();
        if let Some(claim) = arriving.get(caller.as_str()) {
            return Arrival::Behind(claim.released.clone().notified_owned());
        }
        let background = identity.background();
        if arriving
            .values()
            .filter(|claim| claim.background == background)
            .count()
            >= limit
        {
            return Arrival::Full;
        }
        arriving.insert(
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
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut principals = self.principals.lock().unwrap_or_else(|e| e.into_inner());
        let Some(arriving) = principals.get_mut(&self.principal) else {
            return;
        };
        if let Some(claim) = arriving.remove(&self.caller) {
            claim.released.notify_waiters();
        }
        if arriving.is_empty() {
            principals.remove(&self.principal);
        }
    }
}

pub struct Refusals {
    counts: Mutex<HashMap<&'static str, u64>>,
}
impl Default for Refusals {
    fn default() -> Self {
        Self {
            counts: Mutex::new(HashMap::new()),
        }
    }
}
impl Refusals {
    pub fn count(&self, code: &'static str) {
        *self
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(code)
            .or_default() += 1;
    }
    pub fn flush(&self) {
        for (code, count) in self
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
        {
            tracing::info!(operation = "request.refused", code, count, "refusals");
        }
    }
}
