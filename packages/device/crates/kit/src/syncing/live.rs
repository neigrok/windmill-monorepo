use std::collections::VecDeque;
use std::mem;
use std::time::Duration;

use sync_core::limits::{
    BACKOFF_BASE, BACKOFF_LIVE_CEILING, LIVE_FRAME_BYTES, LIVE_PING, LIVE_PONG, LIVE_QUEUE_BYTES,
    LIVE_QUEUE_FRAMES, REQUEST_TIMEOUT,
};
use sync_replica::clock::ClockReading;
use sync_replica::model::replica_meta::Binding;

use crate::syncing::orders::{Order, SocketId};

// The one socket a store has with its service, by which that tells of a change as it is made. The replica says whether one is kept. This knows the one there is, takes it for broken where it is silent for too long, and has the next one wait after each that failed.
#[derive(Debug)]
pub(crate) struct LiveSocket {
    state: State,
    // How many in a row did not open, or ended of themselves.
    failures: u32,
    // None is opened before this, by the clock that counts sleep.
    opens_at: u64,
}

#[derive(Debug)]
enum State {
    Closed,
    Opening {
        socket: SocketId,
        // Whose it is, as the store stood when it was asked for.
        binding: Binding,
        // When nobody waits for it any more.
        until: u64,
    },
    // It opened, which the engine is still to be told.
    Opened(Kept),
    Open(Kept),
    // It did not open, or ended of itself, which the engine is still to be told.
    Ended {
        opened_at: Option<u64>,
    },
    // It was closed here, which the engine is still to be told too.
    Shut,
}

// A socket that is open, with the messages it brought that were not taken in yet.
#[derive(Debug)]
struct Kept {
    socket: SocketId,
    binding: Binding,
    messages: VecDeque<Vec<u8>>,
    // They came faster than they were taken in, or one was longer than any the service sends. A pull brings what they told.
    is_flooded: bool,
    // Something came since the last step.
    is_heard: bool,
    opened_at: u64,
    heard_at: u64,
    // When it was asked whether it is still there, until it says anything.
    asked_at: Option<u64>,
}

impl LiveSocket {
    // The next one after a socket that stayed open so long waits as after the first that failed.
    const STAYS: Duration = Duration::from_secs(30);
    const PING: &'static str = r#"{"op":"ping"}"#;
    const PONG: &'static [u8] = br#"{"op":"pong"}"#;
    // The random bytes that one wait is drawn from.
    pub const DRAWS: usize = 8;

    pub fn new() -> LiveSocket {
        LiveSocket {
            state: State::Closed,
            failures: 0,
            opens_at: 0,
        }
    }

    pub fn may_open(&self, moment: &ClockReading) -> bool {
        matches!(self.state, State::Closed) && self.opens_at <= moment.mono()
    }

    pub fn open(&mut self, socket: SocketId, binding: Binding, moment: &ClockReading) {
        self.state = State::Opening {
            socket,
            binding,
            until: LiveSocket::after(moment.mono(), REQUEST_TIMEOUT),
        };
    }

    // Word of a socket that is not kept any more is let go of, here and below.
    pub fn hear_opening(&mut self, opened: SocketId) {
        let State::Opening {
            socket, binding, ..
        } = &self.state
        else {
            return;
        };
        if *socket != opened {
            return;
        }

        self.state = State::Opened(Kept {
            socket: opened,
            binding: binding.clone(),
            messages: VecDeque::new(),
            is_flooded: false,
            is_heard: true,
            opened_at: 0,
            heard_at: 0,
            asked_at: None,
        });
    }

    pub fn hear_message(&mut self, from: SocketId, message: Vec<u8>) {
        let (State::Opened(kept) | State::Open(kept)) = &mut self.state else {
            return;
        };
        if kept.socket != from {
            return;
        }

        kept.is_heard = true;
        if message != LiveSocket::PONG {
            kept.hold(message);
        }
    }

    pub fn hear_end(&mut self, ended: SocketId) {
        if self.socket() == Some(ended) {
            self.end();
        }
    }

    // What time does to it: one that opens or answers too late has broken, and one that said nothing for a while is asked whether it is there.
    pub fn look_at(&mut self, moment: &ClockReading) -> Option<Order> {
        let now = moment.mono();
        if self.has_stayed(now) {
            self.failures = 0;
        }

        let kept = match &mut self.state {
            State::Opening { until, .. } if *until <= now => return self.break_off(),
            State::Open(kept) => kept,
            State::Closed
            | State::Opening { .. }
            | State::Opened(_)
            | State::Ended { .. }
            | State::Shut => return None,
        };

        if kept.is_flooded {
            return self.break_off();
        }
        if mem::take(&mut kept.is_heard) {
            kept.heard_at = now;
            kept.asked_at = None;
        }
        if kept.speaks_by() > now {
            return None;
        }
        if kept.asked_at.is_some() {
            return self.break_off();
        }
        kept.asked_at = Some(now);
        self.say(LiveSocket::PING)
    }

    // Whom it was opened as, once it is open, and whether the one before it failed.
    pub fn take_opening(&mut self, moment: &ClockReading) -> Option<(Binding, bool)> {
        let State::Opened(kept) = &mut self.state else {
            return None;
        };
        let binding = kept.binding.clone();

        self.state = State::Open(Kept {
            socket: kept.socket,
            binding: binding.clone(),
            messages: mem::take(&mut kept.messages),
            is_flooded: kept.is_flooded,
            is_heard: kept.is_heard,
            opened_at: moment.mono(),
            heard_at: moment.mono(),
            asked_at: None,
        });
        Some((binding, self.failures > 0))
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.state, State::Ended { .. })
    }

    pub fn is_shut(&self) -> bool {
        matches!(self.state, State::Shut)
    }

    // The engine knows that none is there.
    pub fn forget_shut(&mut self) {
        self.state = State::Closed;
    }

    // The next one waits, a random time below a bound that doubles with each that failed. Without random bytes it waits the whole of it.
    pub fn wait_for_next(&mut self, moment: &ClockReading, drawn: Option<[u8; LiveSocket::DRAWS]>) {
        let doubled = BACKOFF_BASE.saturating_mul(2_u32.saturating_pow(self.failures));
        let bound = doubled.min(BACKOFF_LIVE_CEILING).as_millis();
        let drawn = drawn.map_or(u64::MAX, u64::from_be_bytes);
        let slept = u64::try_from((u128::from(drawn) * bound) >> u64::BITS).unwrap_or(u64::MAX);

        self.state = State::Closed;
        self.failures = self.failures.saturating_add(1);
        self.opens_at = moment.mono().saturating_add(slept);
    }

    // The first message that was not taken in, and whose socket brought it.
    pub fn message(&self) -> Option<(&Binding, &[u8])> {
        let kept = self.kept()?;
        kept.messages.front().map(|message| (&kept.binding, message.as_slice()))
    }

    pub fn take_message(&mut self) {
        if let State::Open(kept) = &mut self.state {
            kept.messages.pop_front();
        }
    }

    pub fn say(&self, text: &str) -> Option<Order> {
        self.kept().map(|kept| Order::SendLive {
            socket: kept.socket,
            text: text.into(),
        })
    }

    // It is taken for one that ended of itself.
    pub fn break_off(&mut self) -> Option<Order> {
        let socket = self.socket()?;
        self.end();
        Some(Order::CloseLive(socket))
    }

    // It is not kept any more, which is nobody's failure: the next one opens as soon as one is to be kept.
    pub fn close(&mut self) -> Option<Order> {
        self.opens_at = 0;
        let socket = self.socket()?;
        self.state = State::Shut;
        Some(Order::CloseLive(socket))
    }

    // What failed before is of no account where the credential is another one.
    pub fn begin_anew(&mut self) -> Option<Order> {
        self.failures = 0;
        self.close()
    }

    // When it is to be looked at again, or a next one may open.
    pub fn looks_at(&self) -> Option<u64> {
        match &self.state {
            State::Closed => Some(self.opens_at),
            State::Opening { until, .. } => Some(*until),
            State::Opened(kept) | State::Open(kept) => Some(kept.speaks_by()),
            State::Ended { .. } | State::Shut => None,
        }
    }

    // It was open for long enough that what failed before it is over, also where it has just ended.
    fn has_stayed(&self, now: u64) -> bool {
        let opened_at = match &self.state {
            State::Open(kept) => Some(kept.opened_at),
            State::Ended { opened_at } => *opened_at,
            State::Closed | State::Opening { .. } | State::Opened(_) | State::Shut => None,
        };
        opened_at.is_some_and(|at| LiveSocket::after(at, LiveSocket::STAYS) <= now)
    }

    fn end(&mut self) {
        let opened_at = self.kept().map(|kept| kept.opened_at);
        self.state = State::Ended { opened_at };
    }

    fn socket(&self) -> Option<SocketId> {
        match &self.state {
            State::Opening { socket, .. } => Some(*socket),
            State::Opened(kept) | State::Open(kept) => Some(kept.socket),
            State::Closed | State::Ended { .. } | State::Shut => None,
        }
    }

    fn kept(&self) -> Option<&Kept> {
        match &self.state {
            State::Open(kept) => Some(kept),
            State::Closed
            | State::Opening { .. }
            | State::Opened(_)
            | State::Ended { .. }
            | State::Shut => None,
        }
    }

    fn after(instant: u64, wait: Duration) -> u64 {
        instant.saturating_add(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX))
    }
}

impl Kept {
    // No more is held than a service lets wait for a phone that reads slowly.
    fn hold(&mut self, message: Vec<u8>) {
        let held: usize = self.messages.iter().map(Vec::len).sum();
        let is_too_long = message.len() > LIVE_FRAME_BYTES.get();
        let is_too_much = held + message.len() > LIVE_QUEUE_BYTES.get();
        if is_too_long || is_too_much || self.messages.len() == LIVE_QUEUE_FRAMES {
            self.is_flooded = true;
            self.messages.clear();
            return;
        }

        self.messages.push_back(message);
    }

    // When something is to have come from it, before it is asked whether it is there or, once it was, taken for broken.
    fn speaks_by(&self) -> u64 {
        match self.asked_at {
            Some(asked_at) => LiveSocket::after(asked_at, LIVE_PONG),
            None => LiveSocket::after(self.heard_at, LIVE_PING),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_may_be_drawn_as_none_at_all_and_the_next_socket_then_opens_at_once() {
        let moment = ClockReading::new(5_000, 1_000, "first boot");
        let mut live = LiveSocket::new();

        live.wait_for_next(&moment, None);
        assert_eq!(live.looks_at(), Some(1_999));
        assert!(!live.may_open(&moment));

        live.wait_for_next(&moment, Some([0; LiveSocket::DRAWS]));
        assert_eq!(live.looks_at(), Some(1_000));
        assert!(live.may_open(&moment));
    }
}
