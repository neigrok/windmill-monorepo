use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use device_ai::refusals::CallRefusal;
use device_app::coach_turn::CoachTurn;
use device_app::turn::Turn;
use device_kit::clock::Clock;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::clock::ClockReading;

// A clock that a test moves.
#[derive(Clone)]
pub struct PlayedClock(Arc<AtomicU64>);

impl PlayedClock {
    pub fn new(now: u64) -> PlayedClock {
        PlayedClock(Arc::new(AtomicU64::new(now)))
    }

    pub fn mono(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn goes_on(&self, millis: u64) {
        self.0.fetch_add(millis, Ordering::SeqCst);
    }
}

impl Clock for PlayedClock {
    fn now(&self) -> ClockReading {
        ClockReading::new(1_800_000_000_000 + self.mono(), self.mono(), "first boot")
    }
}

// What the service sends back to one request, in the bytes of its wire.
pub enum Reply {
    // No connection came about, or it broke before a status.
    Nothing,
    Kept,
    // Something between the phone and the service answered in its place.
    Proxy(u16),
    Refused(CallRefusal),
    // The events that come before the connection ends.
    Events(Vec<Vec<u8>>),
}

impl Reply {
    pub fn event(id: u64, name: &str, data: &Json) -> Vec<u8> {
        let data = Canonical::new(data).into_string();
        format!("id: {id}\nevent: {name}\ndata: {data}\n\n").into_bytes()
    }

    // What of it is said before its events, or all of it where there are none.
    pub fn begin(self, turn: &CoachTurn) -> Vec<Vec<u8>> {
        match self {
            Reply::Nothing => vec![],
            Reply::Kept => {
                turn.begin_answer(204, "");
                vec![]
            }
            Reply::Proxy(status) => {
                turn.begin_answer(status, "text/html");
                vec![]
            }
            Reply::Refused(refusal) => {
                turn.begin_answer(refusal.status(), "application/json; charset=utf-8");
                let refused = ObjectBuilder::new().str("code", refusal.code());
                let refused = refused.json("allowance", Json::Null).object();
                vec![Canonical::new(&refused).into_string().into_bytes()]
            }
            Reply::Events(events) => {
                turn.begin_answer(200, "text/event-stream");
                events
            }
        }
    }
}

// Bytes come in pieces that are cut anywhere.
pub fn hear(turn: &CoachTurn, bytes: &[u8]) -> (bool, Vec<Turn>) {
    let (first, second) = bytes.split_at(bytes.len() / 2);
    let (is_over, turned) = turn.hear_bytes(first);
    if is_over {
        return (true, vec![turned]);
    }

    let (is_over, then) = turn.hear_bytes(second);
    (is_over, vec![turned, then])
}
