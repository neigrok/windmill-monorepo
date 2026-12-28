use std::mem;
use std::sync::{Arc, Weak};
use std::time::Duration;

use sync_core::limits::REQUEST_TIMEOUT;
use sync_replica::clock::ClockReading;
use sync_replica::errors::Refusal;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::DecidedAnswer;
use sync_replica::queries::due::{Due, DueQuery};
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::asked::{AskedRequest, SaidWord};
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::errors::{CallError, TurnError};
use sync_replica_sqlite::function::{LentStore, ReadingFunction};
use sync_replica_sqlite::watch::Settled;

use crate::errors::StoreError;
use crate::syncing::orders::{AskId, Heard, Order, Question, Request, Stepped};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    // With whose account and for which replica. A push names its replica itself.
    Hello(Binding),
    Push,
}

// The one request a store has with its service at a time.
#[derive(Debug)]
enum Exchange {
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
        answer: ServerAnswer,
    },
    // It ended without an answer, which the engine is still to be told.
    Failed,
}

// What one store asks of its service, and when. The replica decides that; this holds what is on its way, compares it with the clock, and is made anew with each opening of the store. Nothing of it is on the disk: what was sent and not answered goes again under its numbers.
#[derive(Debug)]
pub(crate) struct StoreSync {
    // The version of the store's registry, which each request names.
    schema: u64,
    // The opening of the store it speaks for.
    engine: Weak<Engine>,
    last_ask: u64,
    is_behind: bool,
    // The app was left, and the holds still stand.
    is_leaving: bool,
    // An account is leaving, and nothing is asked for it any more.
    is_silent: bool,
    // There may be something to send, or the service may be there again.
    is_kicked: bool,
    // Nobody waits for what is out any more: its credential was replaced or let go, or its account is leaving.
    is_given_up: bool,
    next: Option<ServerAsk>,
    exchange: Exchange,
}

impl StoreSync {
    pub fn new(schema: u64) -> StoreSync {
        StoreSync {
            schema,
            engine: Weak::new(),
            last_ask: 0,
            is_behind: false,
            is_leaving: false,
            is_silent: false,
            is_kicked: true,
            is_given_up: false,
            next: None,
            exchange: Exchange::Idle,
        }
    }

    pub fn kick(&mut self) {
        self.is_kicked = true;
    }

    // Whoever signs in again may be the same, and the replica cannot tell the old credential from the new one: only this can.
    pub fn change_account(&mut self) {
        self.is_given_up = true;
        self.is_kicked = true;
    }

    // Whether the service may be asked. What is out is given up where it may not, and what was put off is asked as soon as it may be again.
    pub fn let_ask(&mut self, may_ask: bool) {
        if self.is_silent != may_ask {
            return;
        }

        self.is_silent = !may_ask;
        self.is_kicked = true;
        if self.is_silent && self.ask_out().is_some() {
            self.is_given_up = true;
        }
    }

    pub fn is_kicked(&self) -> bool {
        self.is_kicked
    }

    // An answer to a request that nobody waits for is let go of here.
    pub fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Answered { ask, answer } => {
                if self.is_given_up || self.ask_out() != Some(ask) {
                    return;
                }
                let out = mem::replace(&mut self.exchange, Exchange::Idle);
                let Exchange::Out { asked, .. } = out else {
                    unreachable!("a request that is out has its number");
                };
                self.exchange = Exchange::Answered { asked, answer };
            }
            Heard::NoAnswer(ask) => {
                if self.ask_out() == Some(ask) {
                    self.exchange = Exchange::Failed;
                }
            }
            Heard::Woke => {}
            Heard::InFront => {
                self.is_behind = false;
                self.is_kicked = true;
            }
            Heard::Behind => {
                self.is_behind = true;
                self.is_leaving = true;
            }
            Heard::NetworkBack => self.is_kicked = true,
        }
    }

    // The next thing to do, in one turn of the engine that writes at most, and what is waited for once nothing is left to do at once.
    pub fn step(&mut self, now: &Now<'_>) -> Result<Stepped, CallError<TurnError>> {
        let mut stepped = self.speak_for(now.engine);

        if self.is_leaving {
            let released = now.engine.decide(AskedRequest::ReleaseAll)?;
            self.is_leaving = false;
            self.is_kicked = true;
            return Ok(stepped.with_turn(released.decided()).with_more());
        }

        let due = now.due()?;
        if let Some(order) = self.outlived(now.moment) {
            stepped = stepped.with_order(order);
        }
        if let Exchange::Failed = &self.exchange {
            self.next = now.hear_no_answer()?;
            self.exchange = Exchange::Idle;
        }
        if let Exchange::Answered { asked, answer, .. } = &self.exchange {
            let answered = now.engine.decide(now.answered(asked, answer.clone()));
            return self.taken(answered, stepped);
        }

        if due.first_hold().is_some_and(|ends| ends <= now.moment.wall()) {
            let released = now.engine.decide(AskedRequest::ReleaseDue(now.moment.clone()))?;
            self.is_kicked = true;
            return Ok(stepped.with_turn(released.decided()).with_more());
        }

        if self.is_kicked {
            let ask = now.engine.hear(SaidWord::Kick(now.moment.clone()))?;
            self.is_kicked = false;
            self.next = ask;
        }
        let stepped = self.ask(&due, now, stepped)?;
        Ok(stepped.with_order(self.wait(&due, now.moment)))
    }

    // An engine that opened the store again knows of no request that the one before it sent, and has released what was held.
    fn speak_for(&mut self, engine: &Arc<Engine>) -> Stepped {
        if Weak::ptr_eq(&self.engine, &Arc::downgrade(engine)) {
            return Stepped::default();
        }

        let given_up = self.ask_out();
        *self = StoreSync {
            engine: Arc::downgrade(engine),
            last_ask: self.last_ask,
            is_behind: self.is_behind,
            is_silent: self.is_silent,
            ..StoreSync::new(self.schema)
        };
        match given_up {
            Some(ask) => Stepped::default().with_order(Order::GiveUp(ask)),
            None => Stepped::default(),
        }
    }

    // A request ends when its time is up, and when its account or its credential was replaced: an answer to an account that left is let go of, and the one that came is asked for at once.
    fn outlived(&mut self, moment: &ClockReading) -> Option<Order> {
        let is_given_up = mem::take(&mut self.is_given_up);
        let is_late = match &self.exchange {
            Exchange::Out { until, .. } => *until <= moment.mono(),
            Exchange::Answered { .. } => false,
            Exchange::Idle | Exchange::Failed => return None,
        };
        if !is_given_up && !is_late {
            return None;
        }

        let given_up = self.ask_out();
        self.exchange = Exchange::Failed;
        given_up.map(Order::GiveUp)
    }

    // One turn over an answer, which is asked again as it is while the turn says so. An answer nobody can read is one that did not come: a network that wants a person to sign in to it answers with a page of its own.
    fn taken(
        &mut self,
        answered: Result<Settled, CallError<TurnError>>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        let settled = match answered {
            Ok(settled) => settled,
            Err(CallError::Failed(error)) => {
                self.exchange = Exchange::Failed;
                if matches!(error, TurnError::Refused(Refusal::UnreadAnswer)) {
                    return Ok(stepped.with_more());
                }
                let failure = StoreError::Call(CallError::Failed(error));
                return Ok(stepped.with_failure(failure).with_more());
            }
            Err(error) => return Err(error),
        };

        let next = settled.decided().next();
        if !next.again() {
            self.next = next.ask();
            self.exchange = Exchange::Idle;
        }
        Ok(stepped.with_turn(settled.decided()).with_more())
    }

    // Asks what is to be asked by now, where the store has whom to ask for and nothing is out.
    fn ask(
        &mut self,
        due: &Due,
        now: &Now<'_>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        if self.is_silent {
            return Ok(stepped);
        }

        let (Exchange::Idle, Some(binding)) = (&self.exchange, due.asks_for()) else {
            return Ok(stepped);
        };

        match self.next {
            Some(ServerAsk::Hello { at }) if at <= now.moment.mono() => {
                Ok(self.send(Question::Hello, binding, now.moment, stepped))
            }
            Some(ServerAsk::Push { at }) if at <= now.moment.mono() => {
                let numbered = now.engine.decide(AskedRequest::Push {
                    app_version: now.app_version.into(),
                    moment: now.moment.clone(),
                })?;
                self.next = numbered.decided().next().ask();

                let stepped = stepped.with_turn(numbered.decided());
                let Some(DecidedAnswer::Push(Some(push))) = numbered.decided().answer() else {
                    return Ok(stepped);
                };
                let question = Question::Push(push.body().clone());
                Ok(self.send(question, binding, now.moment, stepped))
            }
            Some(ServerAsk::Hello { .. } | ServerAsk::Push { .. }) | None => Ok(stepped),
        }
    }

    fn send(
        &mut self,
        question: Question,
        binding: &Binding,
        moment: &ClockReading,
        stepped: Stepped,
    ) -> Stepped {
        let Some(account) = binding.account() else {
            return stepped;
        };

        self.last_ask += 1;
        let ask = AskId::new(self.last_ask);
        self.next = None;
        self.exchange = Exchange::Out {
            ask,
            asked: match &question {
                Question::Hello => Asked::Hello(binding.clone()),
                Question::Push(_) => Asked::Push,
            },
            until: moment.mono().saturating_add(StoreSync::millis(REQUEST_TIMEOUT)),
        };
        let request = Request::new(ask, question, account.clone(), self.schema);
        stepped.with_order(Order::Send(request))
    }

    // The first of what is waited for: the end of a request's time, the next one, and the end of a hold. Behind, or while an account leaves, no timer runs for a request that is still to be made: the app makes it as it comes back, or once somebody may be asked for again.
    fn wait(&self, due: &Due, moment: &ClockReading) -> Order {
        let asks_at = match (&self.exchange, self.next) {
            (Exchange::Out { until, .. }, _) => Some(*until),
            (Exchange::Idle, Some(ServerAsk::Hello { at } | ServerAsk::Push { at }))
                if !self.is_behind && !self.is_silent && due.asks_for().is_some() =>
            {
                Some(at)
            }
            (Exchange::Idle | Exchange::Answered { .. } | Exchange::Failed, _) => None,
        };
        let asks_in = asks_at.map(|at| at.saturating_sub(moment.mono()));
        let hold_ends_in = due.first_hold().map(|ends| ends.saturating_sub(moment.wall()));

        match asks_in.into_iter().chain(hold_ends_in).min() {
            Some(first) => Order::WakeAfter(Duration::from_millis(first)),
            None => Order::Rest,
        }
    }

    fn ask_out(&self) -> Option<AskId> {
        match &self.exchange {
            Exchange::Out { ask, .. } => Some(*ask),
            Exchange::Idle | Exchange::Answered { .. } | Exchange::Failed => None,
        }
    }

    fn millis(duration: Duration) -> u64 {
        u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
    }
}

pub(crate) struct ReadDue(DueQuery);

impl ReadDue {
    pub fn new(app_version: &str) -> ReadDue {
        ReadDue(DueQuery::new(app_version))
    }
}

impl ReadingFunction for ReadDue {
    type Answer = Due;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Due, TurnError> {
        store.read(&self.0)
    }
}

// The engine a step is made with, and when, and by which version of the app.
pub(crate) struct Now<'e> {
    engine: &'e Arc<Engine>,
    app_version: &'e str,
    moment: &'e ClockReading,
}

impl<'e> Now<'e> {
    pub fn new(engine: &'e Arc<Engine>, app_version: &'e str, moment: &'e ClockReading) -> Now<'e> {
        Now {
            engine,
            app_version,
            moment,
        }
    }

    fn due(&self) -> Result<Due, CallError<TurnError>> {
        let due = self.engine.read_through(ReadDue::new(self.app_version))?;
        Ok(due.into_parts().0)
    }

    fn hear_no_answer(&self) -> Result<Option<ServerAsk>, CallError<TurnError>> {
        self.engine.hear(SaidWord::Unanswered {
            moment: self.moment.clone(),
            live: false,
        })
    }

    fn answered(&self, asked: &Asked, answer: ServerAnswer) -> AskedRequest {
        let app_version = self.app_version.into();
        match asked {
            Asked::Hello(asked_under) => AskedRequest::Greeted {
                app_version,
                answer,
                asked_under: asked_under.clone(),
                live: false,
            },
            Asked::Push => AskedRequest::PushAnswered {
                app_version,
                answer,
                live: false,
                moment: self.moment.clone(),
            },
        }
    }
}
