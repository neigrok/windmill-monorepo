use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::decisions::renewal::Renewal;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::hooks::questions::{AskedHooks, HookAnswer, HookAnswers, Hooks};
use crate::identity::Minted;
use crate::instance::request_wait::RequestWait;
use crate::instance::sender::{PushOut, Sender};
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::device_meta::DeviceMeta;
use crate::model::outbox_entry::{EntryState, IntentEvent, OutboxEntry};
use crate::model::replica_meta::{ReplicaMeta, Replicas};
use crate::outcome::{Decided, DecidedAnswer, Next, PushTaken, Telemetry};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::sender::receipt::ScopedReceipt;
use crate::sender::server_answer::{
    PushResult, PushResults, Refused, ServerAnswer, UnreadAnswer, Verdict,
};
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// What the server answered a push. A refusal of the whole push, a new id and a new epoch are taken in one turn. Results are taken in several, so that a person's own write waits for none of them long: the first turn checks the answer and changes nothing of the queue, each later one takes the next few results, and the last moves how far the device holds them. Its host makes the same call again while the turn says so. A process that ends between two turns left every result it had not taken with its entry still sent, and the push that is asked for next brings the same results back.
#[derive(Clone, Debug)]
pub struct PushResponse {
    app_version: Box<str>,
    answer: ServerAnswer,
    // Whether a live channel is open, which would tell of a server that is back.
    live: bool,
    instance: Instance,
    moment: ClockReading,
    // The ids of an answer that ends the replica's old one, and the random bytes of a backoff.
    renewal: Renewal,
    draws: Vec<u8>,
    hook_answers: HookAnswers,
}

impl PushResponse {
    pub const NAME: &'static str = "pushResponse";

    pub fn new(
        app_version: &str,
        answer: ServerAnswer,
        live: bool,
        instance: Instance,
        moment: ClockReading,
    ) -> Self {
        Self {
            app_version: app_version.into(),
            answer,
            live,
            instance,
            moment,
            renewal: Renewal::default(),
            draws: Vec::new(),
            hook_answers: HookAnswers::default(),
        }
    }

    // The same request with an id its host minted for it since: a replica id or an actor. It takes no gesture id and no fork guard.
    pub(crate) fn with_minted(mut self, minted: Minted) -> Self {
        self.renewal = self.renewal.with_minted(minted);
        self
    }

    pub(crate) fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.draws.extend_from_slice(drawn);
        self
    }

    pub(crate) fn with_hook_answer(self, answer: HookAnswer) -> Self {
        let hook_answers = self.hook_answers.with(answer);
        Self {
            hook_answers,
            ..self
        }
    }

    // The version of the app that asked, whether a live channel is open, and the answer: its status, its body in a frame, and the clocks as the request left and as the answer came.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let (app_version, answer, live) = ServerAnswer::decode(args, &[], &given.take_body()?)?;
        let instance = given.take_instance()?;
        let moment = given.take_moment()?;
        let draws = given.take_draws()?;
        let renewal = Renewal::decode(given)?;
        let hook_answers = given.take_hook_answers();

        Ok(Self {
            renewal,
            draws,
            hook_answers,
            ..Self::new(&app_version, answer, live, instance, moment)
        })
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        hooks: &Hooks,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let replicas = Replicas::read(reader, registry)?;
        let device = DeviceMeta::find(reader, registry)?;
        let (Some(replicas), Some(device)) = (replicas, device) else {
            return Err(Stopped::Lacking);
        };

        self.answer.check_body()?;
        let sender = self.instance.sender().clone();
        if self.answer.refuses_build() {
            batch.put(&device.with_upgrade_stop(&self.app_version, registry.version()));
            let decided = Decided::new().with_answer(DecidedAnswer::PushTaken(PushTaken::Upgrade));
            return Ok(decided.with_instance(self.instance_with(sender.with_out(None))));
        }

        // The replica a push went for may have left, or taken another id, before its answer came: nothing of it is anybody's here any more.
        let out = sender.out().cloned();
        let asked_for =
            |meta: &&ReplicaMeta| out.as_ref().is_none_or(|out| out.replica() == meta.replica());
        let Some(meta) = replicas.active().filter(asked_for) else {
            let sender = sender.with_out(None);
            return Ok(Self::taken()
                .with_next(Next::new().with_ask(sender.ask()))
                .with_instance(self.instance_with(sender)));
        };

        // What was answered before and waits for its pull may be thousands, and only a restored server asks after it.
        let sent = KeySet::standing(meta.handle(), EntryState::Sent.name());
        let queue = Queue::read(reader, registry, &[sent], &Ending::none())?;
        let queue = queue.ok_or(Stopped::Lacking)?;
        let actor = self.instance.actor().get();
        let now = self.moment.wall();
        let work = Work::new(registry, meta.clone(), &queue, actor, now);
        let mut work = work.with_products(AskedHooks::new(hooks, &self.hook_answers));

        let binding = meta.binding();
        let decided = if self.answer.is_unauthenticated(binding.account()) {
            self.pause(work, sender, batch)
        } else {
            match self.answer.status() {
                200 => {
                    let results = self.answer.results()?;
                    let epoch = self.answer.epoch()?;
                    let restored = meta.server_epoch().is_some_and(|held| held != epoch);
                    match (restored, out.as_ref().and_then(PushOut::through)) {
                        (_, None) => self.check(work, sender, &results, limits, batch)?,
                        (true, Some(_)) => {
                            self.restart(work, device, sender, &results, reader, batch)?
                        }
                        (false, Some(through)) => {
                            let next = Taking {
                                results: &results,
                                epoch,
                                through,
                                most: limits.results_per_turn(),
                            };
                            self.take(work, sender, &next, reader, batch)?
                        }
                    }
                }
                409 => {
                    let epoch = self.answer.conflict()?;
                    match meta.server_epoch() {
                        Some(held) if held != epoch => {
                            let sender = self.heard(&mut work, sender);
                            self.restart(work, device, sender, &PushResults::none(), reader, batch)?
                        }
                        Some(_) | None => self.reidentify(work, device, sender, epoch, batch)?,
                    }
                }
                400 | 413 => self.shrink(work, sender, reader, batch)?,
                _ => self.fail(work, sender, batch)?,
            }
        };
        Ok(decided)
    }

    fn taken() -> Decided {
        Decided::new().with_answer(DecidedAnswer::PushTaken(PushTaken::Whole))
    }

    fn instance_with(&self, sender: Sender) -> Instance {
        let puller = self.instance.puller().clone();
        let puller = match self.answer.status() {
            200 => puller.served(self.moment.mono()),
            _ => puller,
        };
        self.instance.clone().with_sender(sender).with_puller(puller)
    }

    // What every answer tells whatever else it says: the server's time, and how long it asked for no push.
    fn heard(&self, work: &mut Work<'_>, sender: Sender) -> Sender {
        let mut meta = work.meta().clone();
        if let Some(server_time) = self.answer.server_time() {
            meta = meta.sampled(server_time, self.answer.send(), self.answer.recv());
        }

        let account = meta.binding();
        let unauthenticated = self.answer.is_unauthenticated(account.account());
        let asked = self.answer.retry_after_ms().filter(|_| !unauthenticated);
        let sender = match asked {
            Some(asked) => {
                meta = meta.with_push_retry_at(self.moment.wall().saturating_add(asked));
                let wait = *sender.wait();
                sender.with_wait(wait.asked(self.moment.mono(), asked))
            }
            None => sender,
        };
        work.put_meta(meta);
        sender
    }

    fn drawn(&self) -> Result<[u8; RequestWait::DRAWS], Stopped> {
        let drawn = self.draws.first_chunk::<{ RequestWait::DRAWS }>();
        drawn.copied().ok_or(Stopped::LackingDraws(RequestWait::DRAWS))
    }

    // A sleep before the next push, drawn anew.
    fn backoff(&self, wait: RequestWait) -> Result<RequestWait, Stopped> {
        Ok(wait.backoff(self.moment.mono(), self.live, self.drawn()?))
    }

    fn decided(&self, work: &Work<'_>, sender: Sender, batch: &mut Batch) -> Decided {
        work.offload(batch);
        let decided = Self::taken().with_change(work.change());
        let decided = decided.with_telemetry(work.telemetry().to_vec());
        decided
            .with_next(Next::new().with_ask(sender.ask()))
            .with_instance(self.instance_with(sender))
    }

    // The account is signed out for its server: everything stays as it is until its credential is back, and only a kick asks again.
    fn pause(&self, mut work: Work<'_>, sender: Sender, batch: &mut Batch) -> Decided {
        let sender = self.heard(&mut work, sender).with_out(None);
        work.put_meta(work.meta().clone().paused());
        self.decided(&work, sender, batch).with_next(Next::new())
    }

    // An answer that says nothing of the push: every entry stays sent, and goes again as it was after a while.
    fn fail(
        &self,
        mut work: Work<'_>,
        sender: Sender,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let sender = self.heard(&mut work, sender).with_out(None);
        let wait = self.backoff(*sender.wait())?;
        Ok(self.decided(&work, sender.with_wait(wait), batch))
    }

    // The server takes no push as it was made. One of several entries is halved until the one at fault goes alone, which is then refused, and those sent after it are numbered again. The next push then waits, in the store too: an engine that starts anew waits it out.
    fn shrink(
        &self,
        mut work: Work<'_>,
        sender: Sender,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let malformed = self.answer.status() == 400;
        let sender = self.heard(&mut work, sender);
        if malformed {
            work.report(Telemetry::PushMalformed);
        }

        let sent: Vec<u64> = work.outbox().sent().iter().filter_map(|entry| entry.n()).collect();
        let out = sender.out().cloned();
        let count = out.as_ref().map_or(sent.len(), PushOut::count);
        let mut sender = sender.with_out(None);
        if count > 1 {
            let limit = count.div_ceil(2);
            let decided = self.decided(&work, sender.with_limit(Some(limit)), batch);
            return Ok(decided.with_answer(DecidedAnswer::PushTaken(PushTaken::Halved(limit))));
        }

        let n = out.as_ref().map(PushOut::first_n).or(sent.first().copied());
        let refused = n.and_then(|n| work.outbox().sent_at(n)).map(OutboxEntry::commit_order);
        if let (Some(n), Some(order)) = (n, refused) {
            work.rewind_after(n);
            let code = if malformed { "invalid" } else { "too-large" };
            work.end_refused(reader, order, IntentEvent::Refuse, &Refused::new(code))?;

            let mono = self.moment.mono();
            let wait = sender.wait().refused_alone(mono, self.drawn()?);
            let left = wait.asked_left(mono);
            if left > 0 {
                let until = self.moment.wall().saturating_add(left);
                work.put_meta(work.meta().clone().with_push_retry_at(until));
            }
            sender = sender.with_wait(wait);
        }
        Ok(self.decided(&work, sender.with_limit(None), batch))
    }

    // A decision that ended the replica's old id: the instance stamps under its new actor, and a store that keeps a session remembers the id that was.
    fn renewed(
        &self,
        device: DeviceMeta,
        previous: ReplicaId,
        decided: Decided,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let (replica, actor) = self.renewal.ids()?;
        batch.put(&device.letting_go(&[previous]));

        let instance = decided.instance().cloned().unwrap_or_else(|| self.instance.clone());
        let decided = decided.with_instance(instance.with_actor(actor));
        Ok(decided.with_events(Renewal::told(previous, replica)))
    }

    // The server knows the replica's id as another device's, or its numbers do not follow: the replica takes a new id and sends again what was not answered.
    fn reidentify(
        &self,
        mut work: Work<'_>,
        device: DeviceMeta,
        sender: Sender,
        epoch: &str,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let (replica, _) = self.renewal.ids()?;
        let previous = *work.meta().replica();

        let sender = self.heard(&mut work, sender).with_out(None);
        work.adopt_epoch(epoch);
        work.reidentify(replica);
        let wait = sender.wait().answered(self.moment.mono());
        let decided = self.decided(&work, sender.with_wait(wait), batch);
        self.renewed(device, previous, decided, batch)
    }

    // The server was restored. What this answer accepted counts under the new epoch where nothing older the server may have lost is still waited for, and everything else begins again, all in one turn: between two of them an entry would stand as answered by an epoch that is no more.
    fn restart(
        &self,
        mut work: Work<'_>,
        device: DeviceMeta,
        sender: Sender,
        results: &PushResults,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let epoch = self.answer.epoch()?;
        let previous = *work.meta().replica();
        let sender = sender.with_out(None);

        let answered = KeySet::standing(work.meta().handle(), EntryState::Acked.name());
        work.join(reader, &[answered].into())?;
        let entries = work.outbox().entries().into_iter();
        let mut acked = entries.filter(|entry| entry.state() == EntryState::Acked);
        let all_of_epoch = acked.all(|entry| entry.result_epoch() == Some(epoch));
        if all_of_epoch {
            let answered = results.results().iter().filter_map(|result| {
                let order = work.outbox().sent_at(result.n())?.commit_order();
                match result.verdict() {
                    Verdict::Ok(accepted) => Some((order, result, accepted)),
                    Verdict::Refused(_) => None,
                }
            });
            let answered: Vec<_> = answered.collect();
            let heard: Vec<&PushResult> = answered.iter().map(|(_, result, _)| *result).collect();
            for (place, (order, _, accepted)) in answered.iter().enumerate() {
                work.hear_next(reader, &heard[place..], epoch)?;
                work.accept(reader, *order, accepted, epoch)?;
            }
        }

        work.change_epoch(reader, epoch)?;
        let (replica, _) = self.renewal.ids()?;
        work.reidentify(replica);
        let wait = sender.wait().answered(self.moment.mono());
        let decided = self.decided(&work, sender.with_wait(wait), batch);
        self.renewed(device, previous, decided, batch)
    }

    // An answer longer than the law lets one that answers a scoped command be is no answer. One result of it whose receipt does not hold together is told of, and taken as no more than its write.
    fn report_unread(
        &self,
        work: &mut Work<'_>,
        results: &PushResults,
        limits: &Limits,
    ) -> Result<(), Stopped> {
        let mut unread = false;
        for result in results.results() {
            let (Some(entry), Verdict::Ok(accepted)) =
                (work.outbox().sent_at(result.n()), result.verdict())
            else {
                continue;
            };

            let too_long = self.answer.body_bytes() > limits.scoped_response_max_bytes().get();
            if entry.is_scoped() && too_long {
                return Err(Stopped::from(UnreadAnswer));
            }
            unread |= ScopedReceipt::new(work.registry(), entry, accepted).is_err();
        }

        if unread {
            work.report(Telemetry::PushMalformed);
        }
        Ok(())
    }

    // The first turn of an answer with results: it holds together whole, or nothing of it is taken.
    fn check(
        &self,
        mut work: Work<'_>,
        sender: Sender,
        results: &PushResults,
        limits: &Limits,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        self.report_unread(&mut work, results, limits)?;
        let sender = self.heard(&mut work, sender);

        let out = sender.out().cloned();
        let out = out.unwrap_or_else(|| PushOut::new(*work.meta().replica(), 0, 0));
        let wait = sender.wait().taken();
        let sender = sender.with_wait(wait);
        let sender = sender.with_out(Some(out.taken_through(0, BTreeSet::new())));
        Ok(self.decided(&work, sender, batch).with_next(Next::new().with_again()))
    }

    // A later turn: the next few results, each with its entry. The last one moves how far the device holds them, and answers the scopes of all that was accepted.
    fn take(
        &self,
        mut work: Work<'_>,
        sender: Sender,
        next: &Taking<'_>,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let last_n = next.results.last_n();
        let mut taken = 0;
        let mut through = next.through;
        let mut acked: BTreeSet<ScopeRef> = BTreeSet::new();
        let mut whole = true;

        for (place, result) in next.results.results().iter().enumerate() {
            if result.n() <= next.through {
                continue;
            }
            let Some(order) = work.outbox().sent_at(result.n()).map(OutboxEntry::commit_order)
            else {
                continue;
            };
            if taken == next.most {
                whole = false;
                break;
            }

            let upcoming = next.results.results()[place..].iter();
            let upcoming = upcoming.filter(|result| work.outbox().sent_at(result.n()).is_some());
            let upcoming: Vec<&PushResult> = upcoming.take(next.most - taken).collect();
            work.hear_next(reader, &upcoming, next.epoch)?;

            work.adopt_epoch(next.epoch);
            match result.verdict() {
                Verdict::Ok(accepted) => {
                    acked.extend(work.accept(reader, order, accepted, next.epoch)?);
                }
                Verdict::Refused(refused) => work.refuse(reader, order, refused, last_n)?,
            }
            taken += 1;
            through = result.n();
        }

        let out = sender.out().cloned();
        let out = out.map(|out| out.taken_through(through, acked));
        if !whole {
            let decided = self.decided(&work, sender.with_out(out), batch);
            return Ok(decided.with_next(Next::new().with_again()));
        }

        work.adopt_epoch(next.epoch);
        if let Some(acked_through) = next.results.acked_through() {
            work.put_meta(work.meta().clone().with_ack_through(acked_through));
        }

        let wait = *sender.wait();
        let wait = match next.results.skewed() {
            true => self.backoff(wait)?.after_skew(),
            false => wait.answered(self.moment.mono()),
        };
        let sender = sender.with_out(None).with_limit(None).with_wait(wait);
        let acked = out.map(|out| out.acked().clone()).unwrap_or_default();
        let instance = self.instance_with(sender.clone());
        let puller = instance.puller().clone().acked(&acked);
        let next = Next::new().with_ask(sender.ask());
        let decided = self.decided(&work, sender, batch).with_next(next);
        Ok(decided.with_instance(instance.with_puller(puller)))
    }
}

// How far one answer's results were taken, and how many the next turn takes.
struct Taking<'a> {
    results: &'a PushResults,
    epoch: &'a str,
    through: u64,
    most: usize,
}
