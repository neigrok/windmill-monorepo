use std::{mem, process};

use device_kit::errors::StoreError;
use device_kit::store::ProductStore;
use device_kit::syncing::orders::{AskId, Heard, Order, SocketId};
use sync_core::limits::BACKOFF_CEILING;
use sync_replica::clock::ClockReading;
use sync_replica::outcome::Telemetry;

use crate::line::{Line, Reply};

// An answer on its way to the phone.
struct Coming {
    at: u64,
    sent_at: u64,
    ask: AskId,
    // A status and a body, or none where the line broke.
    answer: Option<(u16, Vec<u8>)>,
}

// Word of a socket on its way: whether it opened.
struct Opening {
    at: u64,
    socket: SocketId,
    is_open: bool,
}

// One store of a phone with whoever carries its orders out, on a clock a test moves. It decides nothing, as the app's own driver does not.
pub struct Phone {
    store: ProductStore,
    line: Line,
    now: u64,
    wakes_at: Option<u64>,
    wakes: usize,
    changes: usize,
    coming: Vec<Coming>,
    opening: Vec<Opening>,
    given_up: Vec<AskId>,
    failures: Vec<StoreError>,
    told: Vec<Telemetry>,
    // How many steps it took since time last went by.
    steps_at_once: usize,
    // How many more of the instants a process may be killed at it lives through; none where nobody kills it.
    lives: Option<usize>,
}

impl Phone {
    // More steps than this in one instant is a store that never comes to rest.
    const STEPS_AT_ONCE: usize = 1_000;
    // And more requests than this is one that asks without a rest: three hours in front without a service take some 1,440.
    const REQUESTS: usize = 2_000;
    // The wall clock as the test begins. The clock that counts sleep begins at none.
    const BEGINS_AT: u64 = 1_800_000_000_000;

    pub fn new(store: ProductStore, line: Line) -> Phone {
        Phone {
            store,
            line,
            now: 0,
            wakes_at: None,
            wakes: 0,
            changes: 0,
            coming: vec![],
            opening: vec![],
            given_up: vec![],
            failures: vec![],
            told: vec![],
            steps_at_once: 0,
            lives: None,
        }
    }

    // Kills its process at one instant between two things it does.
    pub fn dying_after(self, lives: usize) -> Phone {
        Phone {
            lives: Some(lives),
            ..self
        }
    }

    fn live_on(&mut self) {
        match self.lives {
            Some(0) => process::abort(),
            Some(lives) => self.lives = Some(lives - 1),
            None => {}
        }
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    pub fn line(&mut self) -> &mut Line {
        &mut self.line
    }

    pub fn moment(&self) -> ClockReading {
        Phone::reading(self.now)
    }

    // How often a step told whoever shows the store to read it again.
    pub fn changes(&self) -> usize {
        self.changes
    }

    // How often its timer fired.
    pub fn wakes(&self) -> usize {
        self.wakes
    }

    // How long it waits for its timer, or none where it rests.
    pub fn waits(&self) -> Option<u64> {
        self.wakes_at.map(|at| at - self.now)
    }

    // Whether an answer, or word that none comes, is on its way.
    pub fn is_asking(&self) -> bool {
        !self.coming.is_empty()
    }

    // The requests its store told it to wait for no longer.
    pub fn given_up(&self) -> &[AskId] {
        &self.given_up
    }

    // What its replica said of itself, for us to hear of.
    pub fn told(&self) -> &[Telemetry] {
        &self.told
    }

    pub fn take_failures(&mut self) -> Vec<StoreError> {
        mem::take(&mut self.failures)
    }

    pub fn hear(&mut self, heard: Heard) {
        self.store.hear(heard);
        self.step();
    }

    // Steps the store until it has nothing to do at once.
    pub fn step(&mut self) {
        while self.step_once() {}
    }

    // One step, and what it ordered carried out; whether another is to follow at once.
    pub fn step_once(&mut self) -> bool {
        self.steps_at_once += 1;
        assert!(
            self.steps_at_once < Phone::STEPS_AT_ONCE,
            "it never comes to rest"
        );

        self.live_on();
        let stepped = match self.store.step("1.0.0", &self.moment()) {
            Ok(stepped) => stepped,
            // As the app does, it asks again after the longest wait between two tries.
            Err(error) => {
                self.failures.push(error);
                self.wakes_at =
                    Some(self.now + u64::try_from(BACKOFF_CEILING.as_millis()).unwrap());
                return false;
            }
        };
        self.live_on();
        self.failures.extend_from_slice(stepped.failures());
        self.told.extend_from_slice(stepped.told());
        self.changes += usize::from(stepped.has_changed());
        for order in stepped.orders() {
            self.carry_out(order);
        }
        stepped.has_more()
    }

    fn carry_out(&mut self, order: &Order) {
        match order {
            Order::Send(request) => {
                assert!(
                    self.line.sent().len() < Phone::REQUESTS,
                    "it asks without a rest"
                );

                let (after, answer) = match self.line.carry(request, self.moment().wall()) {
                    Reply::Answer {
                        after,
                        status,
                        body,
                    } => (after, Some((status, body))),
                    Reply::None { after } => (after, None),
                    Reply::Never => return,
                };
                self.coming.push(Coming {
                    at: self.now + after,
                    sent_at: self.now,
                    ask: request.ask(),
                    answer,
                });
                self.live_on();
            }
            // What was given up may still come, as an answer that was already read does.
            Order::GiveUp(ask) => self.given_up.push(*ask),
            Order::WakeAfter(after) => {
                self.wakes_at = Some(self.now + u64::try_from(after.as_millis()).unwrap());
            }
            Order::Rest => self.wakes_at = None,
            Order::OpenLive(socket) => {
                let server_now = self.moment().wall();
                if let Some(is_open) = self.line.connect(socket, server_now) {
                    self.opening.push(Opening {
                        at: self.now + Line::ROUND_TRIP,
                        socket: socket.id(),
                        is_open,
                    });
                }
            }
            Order::SendLive { socket, text } => self.line.say(*socket, text),
            Order::CloseLive(socket) => self.line.hang_up(*socket),
        }
    }

    // Time goes by while the process is frozen: nothing runs, and what was to come waits.
    pub fn freeze(&mut self, millis: u64) {
        self.go_on(millis);
    }

    fn go_on(&mut self, millis: u64) {
        if millis > 0 {
            self.steps_at_once = 0;
        }
        self.now += millis;
    }

    // Time goes by, and what comes and what wakes the store does so when it is due.
    pub fn run(&mut self, millis: u64) {
        let ends_at = self.now + millis;

        loop {
            self.take_in_messages();

            let arrives = self.coming.iter().map(|coming| coming.at);
            let opens = self.opening.iter().map(|opening| opening.at);
            let next = arrives.chain(opens).chain(self.wakes_at).min();
            let Some(next) = next.filter(|next| *next <= ends_at) else {
                break;
            };
            self.go_on(next.saturating_sub(self.now));

            if let Some(place) = self.opening.iter().position(|opening| opening.at <= self.now) {
                let opening = self.opening.remove(place);
                self.hear(match opening.is_open {
                    true => Heard::LiveOpened(opening.socket),
                    false => Heard::LiveEnded(opening.socket),
                });
                continue;
            }
            match self.coming.iter().position(|coming| coming.at <= self.now) {
                Some(place) => {
                    let coming = self.coming.remove(place);
                    self.arrive(coming);
                }
                None => {
                    self.wakes_at = None;
                    self.wakes += 1;
                    self.hear(Heard::Woke);
                }
            }
        }
        self.go_on(ends_at.saturating_sub(self.now));
    }

    // What came over its sockets, each word in the order it was said.
    fn take_in_messages(&mut self) {
        loop {
            let brought = self.line.brought();
            if brought.is_empty() {
                return;
            }
            for (socket, text) in brought {
                self.hear(match text {
                    Some(text) => Heard::LiveMessage {
                        socket,
                        bytes: text.into_bytes(),
                    },
                    None => Heard::LiveEnded(socket),
                });
            }
        }
    }

    // Waits for the next answer, and says it to the store, which takes no step yet.
    pub fn receive_next(&mut self) {
        let coming = self.coming.iter().enumerate().min_by_key(|(_, coming)| coming.at);
        let (place, at) = coming.map(|(place, coming)| (place, coming.at)).unwrap();
        self.go_on(at.saturating_sub(self.now));

        let coming = self.coming.remove(place);
        let heard = self.read(coming);
        self.store.hear(heard);
    }

    fn arrive(&mut self, coming: Coming) {
        let heard = self.read(coming);
        self.hear(heard);
    }

    fn read(&self, coming: Coming) -> Heard {
        match coming.answer {
            Some((status, body)) => {
                let sent_at = Phone::reading(coming.sent_at);
                self.store.receive(coming.ask, status, body, sent_at, self.moment())
            }
            None => Heard::NoAnswer(coming.ask),
        }
    }

    fn reading(now: u64) -> ClockReading {
        ClockReading::new(Phone::BEGINS_AT + now, now, "first boot")
    }
}
