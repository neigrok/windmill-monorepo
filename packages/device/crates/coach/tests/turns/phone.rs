use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::vec;

use device_ai::consent::AiConsent;
use device_ai::ids::{CallId, CallIds};
use device_coach::turn::{Connection, TurnPorts};

// One switch of the phone: that Coach is on, or that there is a connection.
#[derive(Clone)]
pub struct Switch(Arc<AtomicBool>);

impl Switch {
    pub fn new(is_on: bool) -> Switch {
        Switch(Arc::new(AtomicBool::new(is_on)))
    }

    pub fn turn_off(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl AiConsent for Switch {
    fn is_turned_on(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl Connection for Switch {
    fn is_connected(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

pub struct ListedCallIds(vec::IntoIter<CallId>);

impl CallIds for ListedCallIds {
    fn mint(&mut self) -> Option<CallId> {
        self.0.next()
    }
}

// The phone a turn runs on, as a test sets it.
#[derive(Clone)]
pub struct Phone {
    pub consent: Switch,
    pub connection: Switch,
    // Each piece of an answer is shown as it comes, unless a test says otherwise.
    pub shown_every_ms: u64,
}

impl Phone {
    pub fn new(is_connected: bool) -> Phone {
        Phone {
            consent: Switch::new(true),
            connection: Switch::new(is_connected),
            shown_every_ms: 0,
        }
    }

    pub fn ports(&self, calls: Vec<CallId>) -> TurnPorts {
        TurnPorts::new(
            Arc::new(self.consent.clone()),
            Arc::new(self.connection.clone()),
            Box::new(ListedCallIds(calls.into_iter())),
            self.shown_every_ms,
        )
    }
}
