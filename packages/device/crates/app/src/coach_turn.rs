use std::mem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use device_account::ai_answers::AiFeature;
use device_account::event_queue::Event;
use device_ai::asking::Asking;
use device_ai::doors::DoorFault;
use device_ai::passes::{PassDesk, PassNumber, PassSeat, PassUse};
use device_ai::service::ServiceHeard;
use device_ai::wire::allowance::Allowance;
use device_coach::end::TurnOver;
use device_coach::product::{Abilities, ProductFailure, Ran, TurnRecords};
use device_coach::profile::Profile;
use device_coach::told::{SeatKind, Told};
use device_coach::turn::{self, Connection, Heard, Next, TurnPorts};
use device_gym::coach::link_call::LinkCall;
use device_kit::clock::Clock;
use device_kit::service_call::{CallFault, ServiceAnswer};
use device_kit::syncing::orders;
use sync_core::json::Json;

use crate::ai_call::{DrawnCallIds, PhoneConsent};
use crate::device::Device;
use crate::entry::Entry;
use crate::report::{CallName, Cause, Report};
use crate::service_line::{LineNeed, SentCall, ServiceLine};
use crate::turn::{Lane, Turn};

// A product with a Coach, for one turn over its store.
pub trait CoachProduct: TurnRecords + Abilities + Send {
    // Whose store it writes.
    fn lane(&self) -> Lane;

    // Whether its store was written and has something to do by itself.
    fn is_kicked(&self) -> bool;

    // The conversation that the question stands in, once it does. None of a turn that an earlier process left.
    fn conversation(&self) -> Option<&str>;

    // Whether anything but the words of the answer was written since this was asked last.
    fn take_change(&mut self) -> bool;

    // How often the words of the answer were written, or may have been.
    fn text_writes(&self) -> u32;

    // What the turn told of itself, as an event of the product's, where it has one for that.
    fn hear_told(&mut self, told: &Told) -> Option<Event>;

    // What went wrong since this was asked last.
    fn take_reports(&mut self) -> Vec<Report>;

    // Lets go of the pictures that nothing names any more.
    fn sweep_pictures(&mut self);

    // What the gym's service is asked for the call that waits for it. None while none does.
    fn link_call(&self) -> Option<&LinkCall>;

    // Writes down that call with what the service answered.
    fn hear_link(&mut self, heard: Result<Json, CallFault>) -> Result<Ran, ProductFailure>;
}

// Whether the phone has a network, as it last said. Until it says otherwise it has one.
pub struct PhoneConnection(AtomicBool);

impl PhoneConnection {
    pub fn new() -> PhoneConnection {
        PhoneConnection(AtomicBool::new(true))
    }

    pub fn hear(&self, heard: &orders::Heard) {
        match heard {
            orders::Heard::NetworkBack => self.0.store(true, Ordering::Release),
            orders::Heard::NetworkGone => self.0.store(false, Ordering::Release),
            orders::Heard::Answered { .. }
            | orders::Heard::Pulled { .. }
            | orders::Heard::NoAnswer(_)
            | orders::Heard::LiveOpened(_)
            | orders::Heard::LiveMessage { .. }
            | orders::Heard::LiveEnded(_)
            | orders::Heard::Woke
            | orders::Heard::InFront
            | orders::Heard::Behind => {}
        }
    }
}

impl Default for PhoneConnection {
    fn default() -> Self {
        Self::new()
    }
}

impl Connection for PhoneConnection {
    fn is_connected(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

// Whose Coach is asked, over which product.
pub struct CoachAsk {
    product: Box<dyn CoachProduct>,
    profile: Arc<Profile>,
    seat: PassSeat,
}

impl CoachAsk {
    pub fn new(product: Box<dyn CoachProduct>, profile: Arc<Profile>, seat: PassSeat) -> CoachAsk {
        CoachAsk {
            product,
            profile,
            seat,
        }
    }
}

// The one thing to do now for a turn.
#[derive(Clone, PartialEq)]
pub enum TurnNext {
    // `step` makes one call of the product, on the lane of its store.
    Steps,
    NeedsPass { expired: Option<PassNumber> },
    Sends(SentCall),
    // The gym's service is asked, under the credential of whoever the turn is of.
    Asks(LinkCall),
    Waits,
    Over(TurnOver),
}

// The ask that is carried out, by its number, and whether it has a time of its own to end by.
#[derive(Clone, Copy)]
struct Carried {
    number: u64,
    is_timed: bool,
}

struct Standing {
    engine: turn::Turn,
    product: Box<dyn CoachProduct>,
    line: ServiceLine,
    carried: Option<Carried>,
    // Whether the pictures that nothing names are still to be let go of, once the turn is over.
    sweeps: bool,
    // What it told of itself, until that is recorded.
    events: Vec<Event>,
}

impl Standing {
    fn is_listening(&self) -> bool {
        self.carried.is_some_and(|carried| self.engine.listens_to(carried.number))
    }

    // Writes the words that wait, once it is time for that.
    fn show_text(&mut self, now: u64) {
        if self.engine.has_text_to_show(now) {
            self.engine.step(&mut *self.product, now);
        }
    }
}

// One turn of a Coach as a phone carries it: it is told what to do now and says what came of that. The engine decides, the line speaks the wire, and the product's store is written by `step`, and by the pieces of an answer as they are shown.
pub struct CoachTurn {
    lane: Lane,
    usage: PassUse,
    clock: Box<dyn Clock>,
    entry: Entry,
    standing: Mutex<Standing>,
}

impl CoachTurn {
    // Often enough for whoever reads along, and each time the store is written and the conversation is read again.
    const SHOWN_EVERY_MS: u64 = 1000;

    // A question that waits in its field.
    pub fn new(
        ask: CoachAsk,
        ports: TurnPorts,
        passes: Arc<Mutex<PassDesk>>,
        clock: Box<dyn Clock>,
    ) -> CoachTurn {
        CoachTurn::with_engine(ask, ports, passes, clock, turn::Turn::new)
    }

    // What an earlier process left running, if it left any.
    pub fn taking_up(
        ask: CoachAsk,
        ports: TurnPorts,
        passes: Arc<Mutex<PassDesk>>,
        clock: Box<dyn Clock>,
    ) -> CoachTurn {
        let turn = CoachTurn::with_engine(ask, ports, passes, clock, turn::Turn::recovered);
        turn.standing().sweeps = true;

        turn
    }

    fn with_engine(
        ask: CoachAsk,
        ports: TurnPorts,
        passes: Arc<Mutex<PassDesk>>,
        clock: Box<dyn Clock>,
        begin: fn(Arc<Profile>, SeatKind, TurnPorts, u64) -> turn::Turn,
    ) -> CoachTurn {
        let CoachAsk {
            product,
            profile,
            seat,
        } = ask;
        let seat_kind = SeatKind::from(&seat);

        CoachTurn {
            lane: product.lane(),
            usage: PassUse::new(seat, profile.name(), profile.version()),
            entry: Entry::new(),
            standing: Mutex::new(Standing {
                line: ServiceLine::new(profile.label(), passes),
                engine: begin(profile, seat_kind, ports, clock.now().mono()),
                product,
                carried: None,
                sweeps: false,
                events: Vec::new(),
            }),
            clock,
        }
    }

    pub fn lane(&self) -> Lane {
        self.lane
    }

    pub fn usage(&self) -> &PassUse {
        &self.usage
    }

    pub fn conversation(&self) -> Option<String> {
        self.standing().product.conversation().map(str::to_owned)
    }

    // How often the words of the answer were written, or may have been. They are read again each time, and nothing else of the product's.
    pub fn text_writes(&self) -> u32 {
        self.standing().product.text_writes()
    }

    // Whether its answer broke off on the way and is asked for again.
    pub fn is_reconnecting(&self) -> bool {
        self.standing().engine.is_reconnecting()
    }

    // In how many milliseconds the words that came since are to be shown, by `show_text`. None where nothing waits for that.
    pub fn shows_in(&self) -> Option<u64> {
        let now = self.clock.now().mono();
        let shows_at = self.standing().engine.shows_at();

        shows_at.map(|at| at.saturating_sub(now))
    }

    // How it ended, or none while it runs.
    pub fn over(&self) -> Option<TurnOver> {
        let standing = self.standing();
        standing.engine.over().filter(|_| !standing.sweeps).cloned()
    }

    // What to do now, and for how many milliseconds at most before the turn is woken.
    pub fn next(&self) -> (TurnNext, u64) {
        let now = self.clock.now().mono();
        let mut standing = self.standing();
        let Standing {
            engine,
            product,
            line,
            carried,
            sweeps,
            ..
        } = &mut *standing;

        *carried = None;
        match engine.next(now) {
            Next::Step(_) => (TurnNext::Steps, 0),
            Next::Over(_) if *sweeps => (TurnNext::Steps, 0),
            Next::Over(over) => (TurnNext::Over(over.clone()), 0),
            Next::Wait { until } => (TurnNext::Waits, until.saturating_sub(now)),
            Next::Elsewhere => {
                let next = product.link_call().cloned().map_or(TurnNext::Waits, TurnNext::Asks);
                (next, Asking::ASK_AGAIN_FOR_MS)
            }
            Next::Ask { number, ask, until } => {
                *carried = Some(Carried {
                    number,
                    is_timed: until.is_some(),
                });
                let left =
                    until.map_or(Asking::ASK_AGAIN_FOR_MS, |until| until.saturating_sub(now));
                let next = match line.need(ask) {
                    LineNeed::Pass { expired } => TurnNext::NeedsPass { expired },
                    LineNeed::Sends(sent) => TurnNext::Sends(sent),
                };
                (next, left)
            }
        }
    }

    // One call of the product, which writes its store once at most.
    pub fn step(&self) -> Turn {
        self.run(CallName::new("coach.step"), |standing, now| {
            let is_over = standing.engine.over().is_some();
            if is_over && standing.sweeps {
                standing.sweeps = false;
                standing.product.sweep_pictures();
                return;
            }

            standing.engine.step(&mut *standing.product, now);
        })
    }

    // The pass that was found, or why there is none.
    pub fn hear_pass(&self, found: Result<PassNumber, DoorFault>) -> Turn {
        self.run(CallName::new("coach.hear_pass"), |standing, now| {
            let heard = standing.line.hear_pass(found);
            CoachTurn::hear(standing, vec![heard], now);
        })
    }

    // An answer has begun, by its status and the kind of its body.
    pub fn begin_answer(&self, status: u16, content_type: &str) {
        self.standing().line.begin_answer(status, content_type);
    }

    // The next bytes of the answer, and whether nothing more of this answer is listened to.
    pub fn hear_bytes(&self, bytes: &[u8]) -> (bool, Turn) {
        let turn = self.run(CallName::new("coach.hear_bytes"), |standing, now| {
            let heard = standing.line.hear_bytes(bytes).unwrap_or_default();
            CoachTurn::hear(standing, heard, now);
            standing.show_text(now);
        });

        let standing = self.standing();
        let is_over = standing.line.is_over() || !standing.is_listening();
        (is_over, turn)
    }

    // The time that `shows_in` gave is up. Whatever ended the turn before that has written its words.
    pub fn show_text(&self) -> Turn {
        self.run(CallName::new("coach.show_text"), |standing, now| {
            standing.show_text(now)
        })
    }

    // The answer has ended or broken off, or none has begun.
    pub fn end_answer(&self) -> Turn {
        self.run(CallName::new("coach.end_answer"), |standing, now| {
            let heard = standing.line.end_answer();
            CoachTurn::hear(standing, heard.into_iter().collect(), now);
        })
    }

    // What the gym's service answered, and what there is to report of that. It is heard once, and not for a turn that is over.
    pub fn hear_link(&self, answer: ServiceAnswer<'_>) -> (Option<CallFault>, Turn) {
        let mut fault = None;
        let turn = self.run(CallName::new("coach.hear_link"), |standing, now| {
            let is_awaited = standing.engine.waits_for_ability();
            let Some(link) = standing.product.link_call().filter(|_| is_awaited) else {
                return;
            };

            let heard = link.heard(answer);
            fault = heard.as_ref().err().copied();
            let ran = standing.product.hear_link(heard);
            standing.engine.hear(Heard::Ability(ran), now);
        });

        (fault, turn)
    }

    // The time that `next` gave is up. A picture and its pass have none of their own, so whichever hangs is lost.
    pub fn wake(&self) -> Turn {
        self.run(CallName::new("coach.wake"), |standing, now| match standing
            .carried
            .filter(|carried| !carried.is_timed)
        {
            Some(_) => CoachTurn::hear(standing, vec![ServiceHeard::Lost], now),
            None => standing.engine.hear(Heard::Clock, now),
        })
    }

    // The person pressed Stop. A request under way is read to its end, for the service may have taken it already, and whoever only waits asks `next` again at once.
    pub fn stop(&self) -> Turn {
        self.run(CallName::new("coach.stop"), |standing, now| {
            standing.engine.hear(Heard::Stop, now);
        })
    }

    // The phone is about to be another person's. The turn ends here and now, before a store is asked anything for them.
    pub fn change_seat(&self) -> Turn {
        self.run(CallName::new("coach.change_seat"), |standing, now| {
            standing.sweeps = false;
            standing.engine.hear(Heard::SeatChanges, now);

            while let Next::Step(_) = standing.engine.next(now) {
                standing.engine.step(&mut *standing.product, now);
            }
        })
    }

    // What the service said is left to the person, beside its last answer or refusal.
    pub fn allowance(&self) -> Option<Allowance> {
        self.standing().line.allowance()
    }

    // What it told of itself since this was asked last, for our figures.
    pub fn take_events(&self) -> Vec<Event> {
        mem::take(&mut self.standing().events)
    }

    fn standing(&self) -> MutexGuard<'_, Standing> {
        self.standing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // What an ask that was let go of still says is not heard.
    fn hear(standing: &mut Standing, heard: Vec<ServiceHeard>, now: u64) {
        let Some(Carried { number, .. }) = standing.carried else {
            return;
        };

        for heard in heard {
            standing.engine.hear(Heard::Service { number, heard }, now);
        }
    }

    // A product that panics finds the turn at its end, and nothing it was asked for is asked twice.
    fn run(&self, call: CallName, work: impl FnOnce(&mut Standing, u64)) -> Turn {
        let now = self.clock.now().mono();
        let ran = self.entry.run(call, || work(&mut self.standing(), now));

        let mut standing = self.standing();
        let mut reports: Vec<Report> = ran.err().into_iter().collect();
        for told in standing.engine.take_told() {
            let event = standing.product.hear_told(&told);
            standing.events.extend(event);
            match told {
                Told::Fault(fault) => reports.push(Report::new(call, Cause::word(fault.name()))),
                Told::Ability { .. } | Told::Turn(_) => {}
            }
        }
        reports.extend(standing.product.take_reports());
        let turn = reports.into_iter().fold(Turn::default(), Turn::with_report);
        let turn = match standing.product.take_change() {
            true => turn.with_change(self.lane),
            false => turn,
        };

        match standing.product.is_kicked() {
            true => turn.with_more(self.lane),
            false => turn,
        }
    }
}

// The one turn this phone runs, of whichever product.
#[derive(Default)]
pub struct CoachDesk {
    turn: Option<Arc<CoachTurn>>,
    // The products of which nothing is left running by an earlier process, for the person who uses the phone now.
    taken_up: Vec<Lane>,
}

impl CoachDesk {
    // Lets go of a turn that is over. One whose end its store did not take still stands there as running, so it is taken up before the next question.
    fn is_free(&mut self) -> bool {
        let Some(turn) = &self.turn else {
            return true;
        };
        let Some(over) = turn.over() else {
            return false;
        };

        let is_settled = match over {
            TurnOver::Recorded(_) | TurnOver::Withdrawn { .. } | TurnOver::Gone => true,
            TurnOver::Unrecorded(_) => false,
        };
        self.taken_up.retain(|&lane| lane != turn.lane);
        if is_settled {
            self.taken_up.push(turn.lane);
        }
        self.turn = None;
        true
    }

    fn keep(&mut self, turn: CoachTurn) -> Arc<CoachTurn> {
        let turn = Arc::new(turn);
        self.turn = Some(Arc::clone(&turn));
        turn
    }

    // Everything of the person who leaves ends, and what they left is taken up when they come back.
    pub fn change_seat(&mut self) -> Turn {
        self.taken_up.clear();

        self.turn.take().map_or(Turn::default(), |turn| turn.change_seat())
    }
}

impl Device {
    // Sends the question that waits in its field. None while another turn runs, before what an earlier process left was taken up, and for whoever is not the one the phone is used by.
    pub fn ask_coach(&self, ask: CoachAsk) -> Option<Arc<CoachTurn>> {
        self.begin_coach(ask, true)
    }

    // Ends what an earlier process left running, which is done once for each person: by the job that found it, or by whoever opened the app. None for the other of them.
    pub fn take_up_coach(&self, ask: CoachAsk) -> Option<Arc<CoachTurn>> {
        self.begin_coach(ask, false)
    }

    fn begin_coach(&self, ask: CoachAsk, asks_anew: bool) -> Option<Arc<CoachTurn>> {
        // A change of account goes on whole before a turn begins, or finds the turn and ends it.
        let _account = self.account.lock().unwrap_or_else(PoisonError::into_inner);
        let mut desk = self.coach.lock().unwrap_or_else(PoisonError::into_inner);

        let consent = PhoneConsent::new(&self.phone, ask.seat.clone(), AiFeature::Coach);
        let may_begin = desk.is_free()
            && desk.taken_up.contains(&ask.product.lane()) == asks_anew
            && consent.is_seated();
        if !may_begin {
            return None;
        }

        let ports = TurnPorts::new(
            Arc::new(consent),
            Arc::clone(&self.connection) as Arc<dyn Connection + Send + Sync>,
            Box::new(DrawnCallIds),
            CoachTurn::SHOWN_EVERY_MS,
        );
        let passes = Arc::clone(&self.passes);
        let clock = Box::new(self.clock.clone());
        let turn = match asks_anew {
            true => CoachTurn::new(ask, ports, passes, clock),
            false => CoachTurn::taking_up(ask, ports, passes, clock),
        };
        Some(desk.keep(turn))
    }
}
