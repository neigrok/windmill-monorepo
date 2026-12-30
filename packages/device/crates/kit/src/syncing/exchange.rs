use std::mem;

use sync_core::limits::REQUEST_TIMEOUT;
use sync_replica::clock::ClockReading;

use crate::syncing::orders::{AskId, Order};

// The one request of a kind that a store has with its service at a time, from its going out until its answer is taken in.
#[derive(Debug)]
pub(crate) enum Exchange<Asked, Answer> {
    Idle,
    Out {
        ask: AskId,
        asked: Asked,
        // When nobody waits for it any more, by the clock that counts sleep.
        until: u64,
    },
    // Its answer is taken in, a turn at a time.
    Answered {
        asked: Asked,
        answer: Answer,
    },
    // It ended without an answer, which the engine is still to be told.
    Failed,
}

impl<Asked, Answer> Exchange<Asked, Answer> {
    pub fn sent(ask: AskId, asked: Asked, moment: &ClockReading) -> Exchange<Asked, Answer> {
        let longest = u64::try_from(REQUEST_TIMEOUT.as_millis()).unwrap_or(u64::MAX);
        Exchange::Out {
            ask,
            asked,
            until: moment.mono().saturating_add(longest),
        }
    }

    pub fn is_out(&self, asked: AskId) -> bool {
        match self {
            Exchange::Out { ask, .. } => *ask == asked,
            Exchange::Idle | Exchange::Answered { .. } | Exchange::Failed => false,
        }
    }

    // An answer to a request that nobody waits for is let go of here.
    pub fn answer(&mut self, ask: AskId, answer: Answer) {
        if !self.is_out(ask) {
            return;
        }

        let out = mem::replace(self, Exchange::Idle);
        let Exchange::Out { asked, .. } = out else {
            unreachable!("a request that is out has its number");
        };
        *self = Exchange::Answered { asked, answer };
    }

    pub fn fail(&mut self, ask: AskId) {
        if self.is_out(ask) {
            *self = Exchange::Failed;
        }
    }

    // Ends it whether its answer is in or not, and tells whoever still waits for one.
    pub fn give_up(&mut self) -> Option<Order> {
        match mem::replace(self, Exchange::Failed) {
            Exchange::Idle => {
                *self = Exchange::Idle;
                None
            }
            Exchange::Out { ask, .. } => Some(Order::GiveUp(ask)),
            Exchange::Answered { .. } | Exchange::Failed => None,
        }
    }

    pub fn is_late(&self, moment: &ClockReading) -> bool {
        self.ends_at().is_some_and(|until| until <= moment.mono())
    }

    // When its time is up, while it is out.
    pub fn ends_at(&self) -> Option<u64> {
        match self {
            Exchange::Out { until, .. } => Some(*until),
            Exchange::Idle | Exchange::Answered { .. } | Exchange::Failed => None,
        }
    }
}
