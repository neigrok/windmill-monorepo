use std::collections::BTreeSet;
use std::mem;
use std::sync::{Arc, Weak};
use std::time::Duration;

use sync_core::id::ScopeRef;
use sync_replica::clock::ClockReading;
use sync_replica::errors::Refusal;
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::model::replica_meta::Binding;
use sync_replica::model::unread_scopes::UnreadScopes;
use sync_replica::outcome::{DecidedAnswer, Next, Outbound};
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::queries::due::{Due, DueQuery, Silence};
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::asked::{AskedRequest, SaidWord};
use sync_replica_sqlite::entropy::{Entropy, SystemEntropy};
use sync_replica_sqlite::errors::{CallError, TurnError};
use sync_replica_sqlite::function::{LentStore, ReadingFunction};
use sync_replica_sqlite::watch::Settled;

use crate::errors::StoreError;
use crate::syncing::awaits::Awaits;
use crate::syncing::exchange::Exchange;
use crate::syncing::live::LiveSocket;
use crate::syncing::orders::{
    AskId, Heard, Order, Question, Request, Socket, SocketId, Speaker, Stepped,
};
use crate::turn_log::LoggedEngine;

// What the store sends of its own. A pull is asked for beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sent {
    // With whose account and for which replica. A push names its replica itself.
    Hello(Binding),
    Push,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pull;

// What one store asks of its service, and when. The replica decides that; this holds what is on its way, compares it with the clock, and is made anew with each opening of the store. Nothing of it is on the disk: what was sent and not answered goes again under its numbers, and what was not pulled is asked for from where the store stands.
#[derive(Debug)]
pub(crate) struct StoreSync {
    // The version of the store's registry, which each request names.
    schema: u64,
    // The opening of the store it speaks for.
    engine: Weak<LoggedEngine>,
    // What is held open of what others show, each as often as it was opened. The engine of a new opening is told of it again.
    followed: Vec<OpenScope>,
    // The engine follows all of it, and holds nothing of what was open where a process died.
    is_followed: bool,
    // The last number given, to a request or to a socket.
    last_ask: u64,
    is_behind: bool,
    // The engine was told that nobody is before the app.
    is_left: bool,
    // The app was left, and the holds still stand.
    is_leaving: bool,
    // An account is leaving, and nothing is asked for it any more.
    is_silent: bool,
    // There may be something to send, or the service may be there again.
    is_kicked: bool,
    // Anything may have changed at the service since it was last asked.
    is_woken: bool,
    // As the phone last said.
    has_network: bool,
    // The service took nothing the last time it was sent something.
    is_failing: bool,
    // The last request that ended brought an answer of the service's, whatever it said.
    is_answered: bool,
    // What a missing part of the store waits for, as whoever shows that was last told.
    awaits: Awaits,
    // What came between two steps or of one that failed, and the next one tells.
    owed: Stepped,
    // Nobody waits for what is out any more: its credential was replaced or let go, or its account is leaving.
    is_given_up: bool,
    next: Option<ServerAsk>,
    // When the next pull is due, by the clock that counts sleep.
    pulls_at: Option<u64>,
    sending: Exchange<Sent, ServerAnswer>,
    pulling: Exchange<Pull, PullAnswer>,
    // The replica would have a socket kept.
    wants_live: bool,
    live: LiveSocket,
    // What was told of its messages that could not be taken in, by the words a report names it by.
    live_told: BTreeSet<(&'static str, Option<i32>)>,
}

impl StoreSync {
    pub fn new(schema: u64) -> StoreSync {
        StoreSync {
            schema,
            engine: Weak::new(),
            followed: Vec::new(),
            is_followed: false,
            last_ask: 0,
            is_behind: false,
            is_left: false,
            is_leaving: false,
            is_silent: false,
            is_kicked: true,
            is_woken: false,
            has_network: true,
            is_failing: false,
            is_answered: false,
            awaits: Awaits::Answers,
            owed: Stepped::default(),
            is_given_up: false,
            next: None,
            pulls_at: None,
            sending: Exchange::Idle,
            pulling: Exchange::Idle,
            wants_live: false,
            live: LiveSocket::new(),
            live_told: BTreeSet::new(),
        }
    }

    pub fn kick(&mut self) {
        self.is_kicked = true;
    }

    // What somebody else shows is asked for as it is opened, and then as it changes.
    pub fn follow(
        &mut self,
        engine: &Arc<LoggedEngine>,
        scope: &OpenScope,
    ) -> Result<(), CallError<TurnError>> {
        self.speak_for(engine);
        self.follow_again(engine)?;

        engine.decide(AskedRequest::Subscribe(scope.clone()))?;
        self.followed.push(scope.clone());
        self.kick();
        Ok(())
    }

    // With the last of those who had it open it goes from the store too.
    pub fn let_go(
        &mut self,
        engine: &Arc<LoggedEngine>,
        scope: &OpenScope,
    ) -> Result<(), CallError<TurnError>> {
        self.speak_for(engine);
        self.follow_again(engine)?;

        let Some(held) = self.followed.iter().position(|held| held == scope) else {
            return Ok(());
        };
        engine.decide(AskedRequest::Unsubscribe(scope.clone()))?;
        self.followed.remove(held);
        self.kick();
        Ok(())
    }

    // An engine that opened the store follows nothing yet, and may hold what was open where a process died. It says whether anything of that was dropped.
    fn follow_again(&mut self, engine: &LoggedEngine) -> Result<bool, CallError<TurnError>> {
        if self.is_followed {
            return Ok(false);
        }

        for scope in &self.followed {
            engine.decide(AskedRequest::Subscribe(scope.clone()))?;
        }
        let reconciled = engine.decide(AskedRequest::Reconcile)?;
        let dropped = Stepped::default().with_turn(reconciled.decided());
        let has_dropped = dropped.has_changed();

        self.owed = mem::take(&mut self.owed).followed_by(dropped);
        self.is_followed = true;
        Ok(has_dropped)
    }

    // Whoever signs in again may be the same, and the replica cannot tell the old credential from the new one: only this can.
    pub fn change_account(&mut self) {
        self.is_given_up = true;
        self.wake();
    }

    // Whether the service may be asked. What is out is given up where it may not, and what was put off is asked as soon as it may be again.
    pub fn let_ask(&mut self, may_ask: bool) {
        if self.is_silent != may_ask {
            return;
        }

        self.is_silent = !may_ask;
        self.is_given_up |= self.is_silent;
        self.wake();
    }

    // The replica lets go of the scopes a call could not read, and asks for them anew: each was due since the phone started, so no reading of its clocks is needed. What a person made and has not sent stays.
    pub fn forget(
        &mut self,
        engine: &LoggedEngine,
        unread: UnreadScopes,
    ) -> Result<(), CallError<TurnError>> {
        let moment = ClockReading::new(0, 0, "");
        let forgotten = engine.decide(AskedRequest::Forget { unread, moment })?;

        self.owed = mem::take(&mut self.owed).with_turn(forgotten.decided());
        self.is_kicked = true;
        Ok(())
    }

    pub fn has_forgotten(&self) -> bool {
        !self.owed.told().is_empty()
    }

    pub fn is_kicked(&self) -> bool {
        self.is_kicked
    }

    pub fn has_network(&self) -> bool {
        self.has_network
    }

    // Whether the last request of its own that it sent ended without an answer, or with word that the service cannot take it now.
    pub fn is_failing(&self) -> bool {
        self.is_failing
    }

    // Whether the last request that ended brought an answer of the service's, one that says it is busy as well as any other.
    pub fn is_answered(&self) -> bool {
        self.is_answered
    }

    // Whoever shows what waits here is told when that changes, and not at each try.
    fn hear_of_service(&mut self, is_failing: bool) {
        if is_failing != mem::replace(&mut self.is_failing, is_failing) {
            self.owed = mem::take(&mut self.owed).with_change();
        }
    }

    pub fn is_sending(&self, ask: AskId) -> bool {
        self.sending.is_out(ask)
    }

    pub fn is_pulling(&self, ask: AskId) -> bool {
        self.pulling.is_out(ask)
    }

    pub fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Answered { ask, answer } => self.sending.answer(ask, answer),
            Heard::Pulled { ask, answer } => self.pulling.answer(ask, answer),
            Heard::NoAnswer(ask) => {
                self.sending.fail(ask);
                self.pulling.fail(ask);
            }
            Heard::LiveOpened(socket) => self.live.hear_opening(socket),
            Heard::LiveMessage { socket, bytes } => self.live.hear_message(socket, bytes),
            Heard::LiveEnded(socket) => self.live.hear_end(socket),
            Heard::Woke => {}
            Heard::InFront => {
                self.is_behind = false;
                self.wake();
            }
            Heard::Behind => {
                self.is_behind = true;
                self.is_leaving = true;
            }
            Heard::NetworkBack => {
                self.has_network = true;
                self.wake();
            }
            Heard::NetworkGone => self.has_network = false,
        }
    }

    // Both ways may go again at once, whatever each had to wait for.
    fn wake(&mut self) {
        self.is_kicked = true;
        self.is_woken = true;
    }

    // The next thing to do, and what was still to be told. A step that failed leaves that to the one after it.
    pub fn step(&mut self, now: &Now<'_>) -> Result<Stepped, CallError<TurnError>> {
        self.speak_for(now.engine);
        let stepped = self.go_on(now)?;

        Ok(mem::take(&mut self.owed).followed_by(stepped))
    }

    // The next thing to do, in one turn of the engine that writes at most, and what is waited for once nothing is left to do at once. What a person wrote goes before what is taken in: a turn of a long answer to a pull is made only where nothing is to be sent.
    fn go_on(&mut self, now: &Now<'_>) -> Result<Stepped, CallError<TurnError>> {
        let mut stepped = Stepped::default();

        if self.follow_again(now.engine)? {
            return Ok(stepped.with_more());
        }

        if self.is_leaving {
            let released = now.engine.decide(AskedRequest::ReleaseAll)?;
            self.is_leaving = false;
            self.is_kicked = true;
            return Ok(self.taken(&released, stepped));
        }

        let due = now.due()?;
        let awaits = self.awaits(&due);
        if awaits != mem::replace(&mut self.awaits, awaits) {
            self.owed = mem::take(&mut self.owed).with_change();
        }
        for order in self.outlived(now.moment).into_iter().flatten() {
            self.owed = mem::take(&mut self.owed).with_order(order);
        }
        stepped = self.tell_what_ended(now, stepped)?;

        if let Exchange::Answered { asked, answer } = &self.sending {
            let answered =
                now.engine.decide(now.answered(asked, answer.clone(), self.live.is_open()));
            // Such a push is changed before it goes again, so nothing keeps it here.
            let is_heard = matches!(answer.status(), 200 | 400 | 409 | 413);
            return self.answered(answered, is_heard, stepped);
        }
        if due.first_hold().is_some_and(|ends| ends <= now.moment.wall()) {
            let released = now.engine.decide(AskedRequest::ReleaseDue(now.moment.clone()))?;
            self.is_kicked = true;
            return Ok(self.taken(&released, stepped));
        }
        if self.is_kicked {
            let next = now.engine.hear(SaidWord::Kick(now.moment.clone()))?;
            self.is_kicked = false;
            self.next = next.ask();
            stepped = self.adopt(&next, stepped);
        }

        let asks_for = self.asks_for(&due);
        if let (Exchange::Idle, Some(binding)) = (&self.sending, asks_for) {
            match self.next {
                Some(ServerAsk::Hello { at }) if at <= now.moment.mono() => {
                    let hello = self.request(Question::Hello, binding);
                    self.next = None;
                    let asked = Sent::Hello(binding.clone());
                    self.sending = Exchange::sent(hello.ask(), asked, now.moment);
                    stepped = stepped.with_order(Order::Send(hello));
                }
                Some(ServerAsk::Push { at }) if at <= now.moment.mono() => {
                    return self.push(binding, now, stepped);
                }
                Some(ServerAsk::Hello { .. } | ServerAsk::Push { .. }) | None => {}
            }
        }

        // What was ready went, so the service need tell nobody here of a change any more.
        if self.is_behind && !self.is_left {
            let next = now.engine.hear(SaidWord::Behind)?;
            self.is_left = true;
            stepped = self.adopt(&next, stepped);
        }

        // What was ordered so far is carried out whatever becomes of the turn that follows, which may have to be made again.
        stepped = self.keep_socket(&due, now, stepped)?;
        self.owed = mem::take(&mut self.owed).followed_by(mem::take(&mut stepped));

        if let Some((opened_under, message)) = self.live.message() {
            let framed = now.engine.decide(now.framed(opened_under, message));
            return self.framed(framed, stepped);
        }

        if let Exchange::Answered { answer, .. } = &self.pulling {
            let pulled = now.engine.decide(now.pulled(answer.clone(), self.live.is_open()));
            return self.pulled(pulled, stepped);
        }
        let is_pull_due = self.pull_waited_for().is_some_and(|at| at <= now.moment.mono());
        match asks_for {
            Some(binding) if is_pull_due => self.pull(binding, now, stepped),
            Some(_) | None => Ok(stepped.with_order(self.wait(&due, now.moment))),
        }
    }

    // An engine that opened the store again knows of no request that the one before it sent, and has released what was held.
    fn speak_for(&mut self, engine: &Arc<LoggedEngine>) {
        if Weak::ptr_eq(&self.engine, &Arc::downgrade(engine)) {
            return;
        }

        let given_up = [
            self.sending.give_up(),
            self.pulling.give_up(),
            self.live.close(),
        ];
        let given_up = given_up.into_iter().flatten();
        let owed = given_up.fold(mem::take(&mut self.owed), Stepped::with_order);
        *self = StoreSync {
            engine: Arc::downgrade(engine),
            followed: mem::take(&mut self.followed),
            last_ask: self.last_ask,
            is_behind: self.is_behind,
            is_silent: self.is_silent,
            has_network: self.has_network,
            is_failing: self.is_failing,
            is_answered: self.is_answered,
            awaits: self.awaits,
            owed,
            live_told: mem::take(&mut self.live_told),
            ..StoreSync::new(self.schema)
        };
    }

    // A request ends when its time is up, and when its account is leaving or its credential was replaced: an answer to an account that left is let go of, and the one that came is asked for at once.
    fn outlived(&mut self, moment: &ClockReading) -> [Option<Order>; 3] {
        if mem::take(&mut self.is_given_up) {
            return [
                self.sending.give_up(),
                self.pulling.give_up(),
                self.live.begin_anew(),
            ];
        }

        let sent = self.sending.is_late(moment).then(|| self.sending.give_up());
        let pull = self.pulling.is_late(moment).then(|| self.pulling.give_up());
        [sent.flatten(), pull.flatten(), self.live.look_at(moment)]
    }

    // The engine is told of the requests that ended without an answer, and then that it may ask again: so whatever each had to wait for is over once it is woken.
    fn tell_what_ended(
        &mut self,
        now: &Now<'_>,
        mut stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        let live = self.live.is_open();
        if let Exchange::Failed = &self.sending {
            let next = now.engine.hear(SaidWord::Unanswered {
                moment: now.moment.clone(),
                live,
            })?;
            self.sending = Exchange::Idle;
            self.is_answered = false;
            self.next = next.ask();
            self.hear_of_service(true);
            stepped = self.adopt(&next, stepped);
        }

        if let Exchange::Failed = &self.pulling {
            let next = now.engine.hear(SaidWord::PullUnanswered {
                moment: now.moment.clone(),
                live,
            })?;
            self.pulling = Exchange::Idle;
            self.is_answered = false;
            stepped = self.adopt(&next, stepped);
        }

        if self.live.has_ended() {
            let next = now.engine.hear(SaidWord::LiveEnded(now.moment.clone()))?;
            let drawn = SystemEntropy.draw(LiveSocket::DRAWS);
            let drawn = drawn.and_then(|drawn| drawn.try_into().ok());
            self.live.wait_for_next(now.moment, drawn);
            stepped = self.adopt(&next, stepped);
        }
        if self.live.is_shut() {
            let next = now.engine.hear(SaidWord::LiveClosed(now.moment.clone()))?;
            self.live.forget_shut();
            stepped = self.adopt(&next, stepped);
        }

        if self.is_woken {
            let comes_back = self.is_left && !self.is_behind;
            let next = now.engine.hear(match comes_back {
                true => SaidWord::Front(now.moment.clone()),
                false => SaidWord::Woken(now.moment.clone()),
            })?;
            self.is_woken = false;
            self.is_left &= !comes_back;
            stepped = self.adopt(&next, stepped);
        }
        Ok(stepped)
    }

    // What the engine says of the time to come, whatever it was told or asked: when to pull, whether a socket is kept, and what is said over it.
    fn adopt(&mut self, next: &Next, stepped: Stepped) -> Stepped {
        self.pulls_at = next.pull();
        self.wants_live = next.live();

        let said = next.send().iter().filter_map(|outbound| match outbound {
            Outbound::Live(frame) => self.live.say(frame.canonical().as_str()),
            // One process holds the store, so no other is told which scopes it has open.
            Outbound::Scopes(_) => None,
        });
        said.fold(stepped, Stepped::with_order)
    }

    fn keeps_socket(&self, due: &Due) -> bool {
        self.wants_live && self.has_network && !self.is_silent && due.asks_for().is_some()
    }

    // The socket is opened, or told of as it opened, or closed, whichever the engine asks for by now.
    fn keep_socket(
        &mut self,
        due: &Due,
        now: &Now<'_>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        if !self.keeps_socket(due) {
            return Ok(match self.live.close() {
                Some(order) => stepped.with_order(order).with_more(),
                None => stepped,
            });
        }

        if let Some((binding, missed)) = self.live.take_opening(now.moment) {
            let next = now.engine.hear(SaidWord::LiveOpened {
                binding,
                missed,
                moment: now.moment.clone(),
            })?;
            return Ok(self.adopt(&next, stepped));
        }

        let opened_as = due.asks_for().and_then(|binding| Some((binding, binding.account()?)));
        match opened_as {
            Some((binding, account)) if self.live.may_open(now.moment) => {
                self.last_ask += 1;
                let id = SocketId::new(self.last_ask);
                self.live.open(id, binding.clone(), now.moment);
                let socket = Socket::new(id, account.clone(), self.schema);
                Ok(stepped.with_order(Order::OpenLive(socket)))
            }
            Some(_) | None => Ok(stepped),
        }
    }

    // A turn of the engine is made, and another step follows. One that leaves the instance as it was says nothing of what is to come.
    fn taken(&mut self, settled: &Settled, stepped: Stepped) -> Stepped {
        let decided = settled.decided();
        let stepped = stepped.with_turn(decided).with_more();
        match decided.instance() {
            Some(_) => self.adopt(decided.next(), stepped),
            None => stepped,
        }
    }

    // One turn over a message of the socket. One that nobody can read is no word of the service's, so the socket has broken. The next one may well bring the same again, which is told once in the life of a process.
    fn framed(
        &mut self,
        framed: Result<Settled, CallError<TurnError>>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        match framed {
            Ok(settled) => {
                self.live.take_message();
                Ok(self.taken(&settled, stepped))
            }
            Err(error @ CallError::Failed(TurnError::Forgets(_))) => Err(error),
            Err(CallError::Failed(error)) => {
                let is_unread = matches!(error, TurnError::Refused(Refusal::UnreadAnswer));
                let failure = if is_unread {
                    StoreError::LiveMessage
                } else {
                    StoreError::Call(CallError::Failed(error))
                };

                let stepped = self.live.break_off().into_iter().fold(stepped, Stepped::with_order);
                match self.live_told.insert(failure.told()) {
                    true => Ok(stepped.with_failure(failure).with_more()),
                    false => Ok(stepped.with_more()),
                }
            }
            Err(error) => Err(error),
        }
    }

    // One turn over an answer to a hello or a push, which is asked again as it is while the turn says so.
    fn answered(
        &mut self,
        answered: Result<Settled, CallError<TurnError>>,
        is_heard: bool,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        let settled = match answered {
            Ok(settled) => settled,
            Err(error @ CallError::Failed(TurnError::Forgets(_))) => return Err(error),
            Err(CallError::Failed(error)) => {
                self.sending = Exchange::Failed;
                return Ok(StoreSync::untaken(error, stepped));
            }
            Err(error) => return Err(error),
        };

        let next = settled.decided().next();
        if !next.again() {
            self.next = next.ask();
            self.sending = Exchange::Idle;
        }
        self.is_answered = true;
        self.hear_of_service(!is_heard);
        Ok(self.taken(&settled, stepped))
    }

    // One turn over an answer to a pull, some rows of it, on the same terms. An answer of a server that was restored has what was sent to it sent again.
    fn pulled(
        &mut self,
        pulled: Result<Settled, CallError<TurnError>>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        let settled = match pulled {
            Ok(settled) => settled,
            Err(error @ CallError::Failed(TurnError::Forgets(_))) => return Err(error),
            Err(CallError::Failed(error)) => {
                self.pulling = Exchange::Failed;
                return Ok(StoreSync::untaken(error, stepped));
            }
            Err(error) => return Err(error),
        };

        let next = settled.decided().next();
        if let Some(ask) = next.ask() {
            self.next = Some(ask);
        }
        if !next.again() {
            self.pulling = Exchange::Idle;
        }
        self.is_answered = true;
        Ok(self.taken(&settled, stepped))
    }

    // An answer nobody can read is one that did not come: a network that wants a person to sign in to it answers with a page of its own.
    fn untaken(error: TurnError, stepped: Stepped) -> Stepped {
        if matches!(error, TurnError::Refused(Refusal::UnreadAnswer)) {
            return stepped.with_more();
        }
        stepped.with_failure(StoreError::Call(CallError::Failed(error))).with_more()
    }

    fn push(
        &mut self,
        binding: &Binding,
        now: &Now<'_>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        let numbered = now.engine.decide(AskedRequest::Push {
            app_version: now.app_version.into(),
            moment: now.moment.clone(),
        })?;
        self.next = numbered.decided().next().ask();

        let stepped = self.taken(&numbered, stepped);
        let Some(DecidedAnswer::Push(Some(push))) = numbered.decided().answer() else {
            return Ok(stepped);
        };
        let push = self.request(Question::Push(push.body().clone()), binding);
        self.next = None;
        self.sending = Exchange::sent(push.ask(), Sent::Push, now.moment);
        Ok(stepped.with_order(Order::Send(push)))
    }

    fn pull(
        &mut self,
        binding: &Binding,
        now: &Now<'_>,
        stepped: Stepped,
    ) -> Result<Stepped, CallError<TurnError>> {
        let named = now.engine.decide(AskedRequest::Pull {
            app_version: now.app_version.into(),
            moment: now.moment.clone(),
        })?;

        let stepped = self.taken(&named, stepped);
        let Some(DecidedAnswer::Pull(Some(scopes))) = named.decided().answer() else {
            return Ok(stepped);
        };
        let pull = self.request(Question::Pull(scopes.clone()), binding);
        self.pulling = Exchange::sent(pull.ask(), Pull, now.moment);
        Ok(stepped.with_order(Order::Send(pull)))
    }

    fn request(&mut self, question: Question, binding: &Binding) -> Request {
        self.last_ask += 1;
        Request::new(
            AskId::new(self.last_ask),
            question,
            Speaker::new(binding),
            self.schema,
        )
    }

    // The replica the service is asked for now. Where nobody is signed in it hears of the phone only while something of somebody else's is open here.
    fn asks_for<'d>(&self, due: &'d Due) -> Option<&'d Binding> {
        if self.is_silent {
            return None;
        }

        let reads_for = due.reads_for().filter(|_| !self.followed.is_empty());
        due.asks_for().or(reads_for)
    }

    // What the rest of the store waits for. Whoever is signed out needs a newer app only while something of somebody else's is open here, since they ask for nothing else.
    pub fn awaits(&self, due: &Due) -> Awaits {
        let silence = due.silence().filter(|silence| match silence {
            Silence::CredentialFails | Silence::BuildRefused => true,
            Silence::ReaderRefused => !self.followed.is_empty(),
        });

        Awaits::new(silence, self.has_network)
    }

    // Behind nothing is pulled, since nobody looks: the app does it as it comes back.
    fn pull_waited_for(&self) -> Option<u64> {
        match &self.pulling {
            Exchange::Idle if !self.is_behind => self.pulls_at,
            Exchange::Idle
            | Exchange::Out { .. }
            | Exchange::Answered { .. }
            | Exchange::Failed => None,
        }
    }

    // The first of what is waited for: the end of a request's time, the next one, and the end of a hold. Behind, or while an account leaves, no timer runs for a request that is still to be made: the app makes it as it comes back, or once somebody may be asked for again.
    fn wait(&self, due: &Due, moment: &ClockReading) -> Order {
        let sends_at = match (&self.sending, self.next) {
            (Exchange::Idle, Some(ServerAsk::Hello { at } | ServerAsk::Push { at }))
                if !self.is_behind =>
            {
                Some(at)
            }
            (
                Exchange::Idle
                | Exchange::Out { .. }
                | Exchange::Answered { .. }
                | Exchange::Failed,
                _,
            ) => None,
        };
        let asks_at = self.asks_for(due).and_then(|_| {
            let asks_at = sends_at.into_iter().chain(self.pull_waited_for());
            asks_at.min()
        });
        let ends_at = self.sending.ends_at().into_iter().chain(self.pulling.ends_at());

        let looks_at = self.live.looks_at().filter(|_| self.keeps_socket(due));

        let first = asks_at.into_iter().chain(ends_at).chain(looks_at).min();
        let first_in = first.map(|at| at.saturating_sub(moment.mono()));
        let hold_ends_in = due.first_hold().map(|ends| ends.saturating_sub(moment.wall()));
        match first_in.into_iter().chain(hold_ends_in).min() {
            Some(first) => Order::WakeAfter(Duration::from_millis(first)),
            None => Order::Rest,
        }
    }
}

#[derive(Clone)]
pub(crate) struct ReadDue(Box<str>);

impl ReadDue {
    pub fn new(app_version: &str) -> ReadDue {
        ReadDue(app_version.into())
    }
}

impl ReadingFunction for ReadDue {
    type Answer = Due;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Due, TurnError> {
        store.read(&DueQuery::new(&self.0))
    }
}

// Whether all of a scope came since the app was opened. Signed out it is all here.
#[derive(Clone)]
pub(crate) struct ReadCaughtUp(ScopeRef);

impl ReadCaughtUp {
    pub fn new(scope: ScopeRef) -> ReadCaughtUp {
        ReadCaughtUp(scope)
    }
}

impl ReadingFunction for ReadCaughtUp {
    type Answer = bool;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<bool, TurnError> {
        store.has_caught_up(&self.0)
    }
}

// The engine a step is made with, and when, and by which version of the app.
pub(crate) struct Now<'e> {
    engine: &'e Arc<LoggedEngine>,
    app_version: &'e str,
    moment: &'e ClockReading,
}

impl<'e> Now<'e> {
    pub fn new(
        engine: &'e Arc<LoggedEngine>,
        app_version: &'e str,
        moment: &'e ClockReading,
    ) -> Now<'e> {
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

    fn answered(&self, asked: &Sent, answer: ServerAnswer, live: bool) -> AskedRequest {
        let app_version = self.app_version.into();
        match asked {
            Sent::Hello(asked_under) => AskedRequest::Greeted {
                app_version,
                answer,
                asked_under: asked_under.clone(),
                live,
            },
            Sent::Push => AskedRequest::PushAnswered {
                app_version,
                answer,
                live,
                moment: self.moment.clone(),
            },
        }
    }

    fn pulled(&self, answer: PullAnswer, live: bool) -> AskedRequest {
        AskedRequest::PullAnswered {
            app_version: self.app_version.into(),
            answer,
            live,
            moment: self.moment.clone(),
        }
    }

    fn framed(&self, opened_under: &Binding, message: &[u8]) -> AskedRequest {
        AskedRequest::Frame {
            app_version: self.app_version.into(),
            bytes: message.to_vec(),
            opened_under: opened_under.clone(),
            moment: self.moment.clone(),
        }
    }
}
