use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::decisions::renewal::Renewal;
use crate::errors::{FrameFault, Stopped};
use crate::followed::covering::SettledThrough;
use crate::followed::scopes::Followed;
use crate::given::Given;
use crate::identity::Minted;
use crate::instance::puller::{PageOutcome, PullOut, PullPlace, Puller};
use crate::instance::request_wait::RequestWait;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::cursor_rec::CursorRec;
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::Replicas;
use crate::model::scope_records::KnownKind;
use crate::outcome::{Decided, DecidedAnswer, Next, PullTaken};
use crate::puller::arrivals::Arrivals;
use crate::puller::pull_answer::{PageContent, PullAnswer, PulledPage, RowsPage};
use crate::queue::value::Queue;
use crate::sender::server_answer::{ServerAnswer, UnreadAnswer};
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// What the server answered a pull, taken in over as many turns as its rows need, so that a person's own write waits for none of them long. The first turn hears what the answer says of the server itself. Each later one takes the next chunk of a page's rows, or lets go of the next few entries the page covers, or deletes the next few rows a boot replaced. Its host makes the same call again while the turn says so. A page counts as pulled with its last chunk alone, which moves the scope's cursor: a process that ends before it asks for the page again.
#[derive(Clone, Debug)]
pub struct PullResponse {
    app_version: Box<str>,
    answer: PullAnswer,
    // Whether a live channel is open, which would tell of a server that is back.
    live: bool,
    instance: Instance,
    moment: ClockReading,
    renewal: Renewal,
    draws: Vec<u8>,
}

impl PullResponse {
    pub const NAME: &'static str = "pullResponse";

    pub fn new(
        app_version: &str,
        answer: PullAnswer,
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

    // The arguments of an answer to a push, over the body of one to a pull.
    pub fn decode(registry: &Registry, args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let body = given.take_body()?;
        let (app_version, head, live) = ServerAnswer::decode(args, &[], &[])?;
        let send = head.send().clone();
        let recv = head.recv().clone();
        let answer = PullAnswer::new(registry, head.status(), body, send, recv);
        let instance = given.take_instance()?;
        let moment = given.take_moment()?;

        Ok(Self {
            draws: given.take_draws()?,
            renewal: Renewal::decode(given)?,
            ..Self::new(&app_version, answer, live, instance, moment)
        })
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let replicas = Replicas::read(reader, registry)?;
        let device = DeviceMeta::find(reader, registry)?;
        let (Some(replicas), Some(device)) = (replicas, device) else {
            return Err(Stopped::Lacking);
        };

        let head = self.answer.head();
        head.check_body()?;
        let puller = self.instance.puller().clone();
        if head.refuses_build() {
            batch.put(&device.with_upgrade_stop(&self.app_version, registry.version()));
            let decided = Decided::new().with_answer(DecidedAnswer::Pulled(PullTaken::Upgrade));
            let puller = puller.unanswered().slept();
            return Ok(decided.with_instance(self.instance.clone().with_puller(puller)));
        }

        // What a pull went under may stand no longer: another replica is active, its person signed in since, or it took another id. An answer that was taken in already is heard again as one that nothing was asked for.
        let active =
            replicas.active().filter(|meta| puller.out().is_none_or(|out| out.is_of(meta)));
        let Some(meta) = active else {
            let decided = Decided::new().with_answer(DecidedAnswer::Pulled(PullTaken::OfAnother));
            let puller = puller.with_out(None).wanting_every();
            return Ok(decided.with_instance(self.instance.clone().with_puller(puller)));
        };

        let out = puller.out().cloned();
        let out = out.unwrap_or_else(|| PullOut::new(*meta.replica(), meta.binding(), Vec::new()));
        let actor = self.instance.actor().get();
        let queue = Queue::new(Vec::new());
        let work = Work::new(registry, meta.clone(), &queue, actor, self.moment.wall());
        match out.place() {
            PullPlace::Unread => self.hear(work, device, out, reader, batch),
            PullPlace::Rows { .. } | PullPlace::Settling { .. } => {
                self.take(work, out, limits, reader, batch)
            }
        }
    }

    fn decided(
        work: &Work<'_>,
        instance: Instance,
        outcomes: Vec<(ScopeRef, PageOutcome)>,
        batch: &mut Batch,
    ) -> Decided {
        work.offload(batch);
        let decided = Decided::new().with_change(work.change());
        let decided = decided.with_arrived(work.followed().arrived());
        let decided = decided.with_telemetry(work.telemetry().to_vec());
        let answer = DecidedAnswer::Pulled(PullTaken::Pages(outcomes));
        decided.with_answer(answer).with_instance(instance)
    }

    // The random bytes every sleep this answer begins is drawn from.
    fn drawn(&self) -> Result<[u8; RequestWait::DRAWS], Stopped> {
        let drawn = self.draws.first_chunk::<{ RequestWait::DRAWS }>();
        drawn.copied().ok_or(Stopped::LackingDraws(RequestWait::DRAWS))
    }

    // The first turn: the server's time, whether it knows the account, and the epoch it is in, before anything of a page.
    fn hear(
        &self,
        mut work: Work<'_>,
        device: DeviceMeta,
        out: PullOut,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let head = self.answer.head();
        let puller = self.instance.puller().clone();
        if let Some(server_time) = head.server_time() {
            let meta = work.meta().clone();
            work.put_meta(meta.sampled(server_time, head.send(), head.recv()));
        }

        let binding = work.meta().binding();
        if head.is_unauthenticated(binding.account()) {
            work.put_meta(work.meta().clone().paused());
            let instance = self.instance.clone().with_puller(puller.unanswered().slept());
            return Ok(Self::decided(&work, instance, Vec::new(), batch));
        }

        let mono = self.moment.mono();
        if head.status() != 200 {
            let asked: Vec<ScopeRef> = out.asked().iter().map(|(scope, _)| scope.clone()).collect();
            let (faults, due) = puller.faults().clone().failed(&asked, head.status(), mono);
            let faults = match &due {
                Some(scope) => {
                    work.covering().release_joined(reader, scope)?;
                    faults.ended(scope)
                }
                None => faults,
            };

            let wait = puller.wait().backoff(mono, self.live, self.drawn()?);
            let puller = puller.unanswered().with_wait(wait).with_faults(faults);
            let doubts = self.instance.doubts().clone().pulled(&asked, mono, self.drawn()?);
            let instance = self.instance.clone().with_puller(puller).with_doubts(doubts);
            return Ok(Self::decided(&work, instance, Vec::new(), batch));
        }

        let epoch = head.epoch()?;
        let held = work.meta().server_epoch().map(Box::<str>::from);
        let puller = puller.with_out(Some(out.at(PullPlace::page(0)))).served(mono);
        let instance = self.instance.clone().with_puller(puller);
        let again = Next::new().with_again();
        match held {
            Some(held) if *held == *epoch => {
                Ok(Self::decided(&work, instance, Vec::new(), batch).with_next(again))
            }
            Some(_) => {
                work.change_epoch(reader, epoch)?;
                let (replica, actor) = self.renewal.ids()?;
                let previous = *work.meta().replica();
                work.reidentify(replica);
                batch.put(&device.letting_go(&[previous]));

                let sender = instance.sender().clone();
                let wait = sender.wait().kicked(mono);
                let sender = sender.with_out(None).with_wait(wait);
                let next = again.with_ask(sender.ask());
                let instance = instance.with_sender(sender).with_actor(actor);
                // The pages of this answer are the replica's still, under the id it has now.
                let puller = instance.puller().clone();
                let out = puller.out().cloned().map(|out| out.renamed(replica));
                let instance = instance.with_puller(puller.with_out(out));
                let decided = Self::decided(&work, instance, Vec::new(), batch).with_next(next);
                Ok(decided.with_events(Renewal::told(previous, replica)))
            }
            None => {
                work.adopt_epoch(epoch);
                let sender = instance.sender().clone();
                let wait = sender.wait().kicked(mono);
                let sender = sender.with_wait(wait);
                let next = again.with_ask(sender.ask());
                let instance = instance.with_sender(sender);
                Ok(Self::decided(&work, instance, Vec::new(), batch).with_next(next))
            }
        }
    }

    // A later turn: one transaction's worth of the page the answer was taken in to, past those before it that write nothing.
    fn take(
        &self,
        mut work: Work<'_>,
        out: PullOut,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let mut out = out;
        let mut puller = self.instance.puller().clone();
        while let PullPlace::Rows { page: at, .. } | PullPlace::Settling { page: at, .. } =
            out.place()
            && let Some(page) = self.answer.pages().get(at)
        {
            let taken = self.take_page(&mut work, &out, page, limits, reader)?;
            let scope = page.scope();
            if taken.wanted {
                puller = puller.wanting(std::slice::from_ref(scope));
            }
            if taken.joins {
                puller = puller.joining();
            }
            puller = puller.parted(&taken.ended);
            if taken.outcome == PageOutcome::Applied {
                let faults = puller.faults().clone().ended(scope);
                puller = puller.with_faults(faults);
            }

            if let Some(place) = taken.goes_on {
                let mut outcomes = out.outcomes().to_vec();
                outcomes.push((scope.clone(), taken.outcome));
                let puller = puller.with_out(Some(out.at(place)));
                let instance = self.instance.clone().with_puller(puller);
                let decided = Self::decided(&work, instance, outcomes, batch);
                return Ok(decided.with_next(Next::new().with_again()));
            }

            out = out.with_outcome(scope, taken.outcome).at(PullPlace::page(at + 1));
            if taken.wrote {
                let outcomes = out.outcomes().to_vec();
                let puller = puller.with_out(Some(out));
                let instance = self.instance.clone().with_puller(puller);
                let decided = Self::decided(&work, instance, outcomes, batch);
                return Ok(decided.with_next(Next::new().with_again()));
            }
        }

        self.finish(work, out, puller, limits, reader, batch)
    }

    // The pages are done. Rows a boot took the place of go a few a turn, and then the answer is taken in whole.
    fn finish(
        &self,
        mut work: Work<'_>,
        out: PullOut,
        puller: Puller,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let outcomes = out.outcomes().to_vec();
        for (scope, _) in out.asked() {
            if work.followed_mut().sweep(reader, scope, limits.rows_per_turn())? {
                let puller = puller.with_out(Some(out));
                let instance = self.instance.clone().with_puller(puller);
                let decided = Self::decided(&work, instance, outcomes, batch);
                return Ok(decided.with_next(Next::new().with_again()));
            }
        }

        // A scope the answer passed over, whose page did not read or brought it no further is asked for again after a sleep: nothing says the next answer is better.
        let unsaid = out.asked().iter().filter(|(scope, cursor)| {
            let mut pages = self.answer.pages().iter();
            !pages.any(|page| page.scope() == scope && page.advances(cursor.as_ref()))
        });
        let unsaid: Vec<ScopeRef> = unsaid.map(|(scope, _)| scope.clone()).collect();
        let mono = self.moment.mono();
        let wait = match unsaid.is_empty() {
            true => puller.wait().answered(mono),
            false => puller.wait().backoff(mono, self.live, self.drawn()?),
        };

        let mut whole = Vec::new();
        for (scope, outcome) in &outcomes {
            let cursor = work.followed().find_cursor(reader, scope)?;
            let is_whole = cursor.is_some_and(|cursor| cursor.stands_whole().is_some());
            if *outcome == PageOutcome::Applied && is_whole {
                whole.push(scope.clone());
            }
        }
        let puller = puller.taken(mono).with_wait(wait).wanting(&unsaid).reached(&whole);

        // A page of rows ends the doubt of its scope, and an end nobody believed begins one.
        let doubts = self.instance.doubts().clone();
        let doubts =
            outcomes.iter().try_fold(doubts, |doubts, (scope, outcome)| match outcome {
                PageOutcome::Applied => Ok(doubts.answered(scope)),
                PageOutcome::Ignored => Ok(doubts.ended(scope, mono, self.drawn()?)),
                PageOutcome::Partial
                | PageOutcome::Unsettled
                | PageOutcome::Reset
                | PageOutcome::Gone
                | PageOutcome::NotFound
                | PageOutcome::Outside
                | PageOutcome::Stale
                | PageOutcome::Unread => Ok::<_, Stopped>(doubts),
            })?;
        let asked: Vec<ScopeRef> = out.asked().iter().map(|(scope, _)| scope.clone()).collect();
        let doubts = match doubts.unscheduled(&asked).is_empty() {
            true => doubts,
            false => doubts.pulled(&asked, mono, self.drawn()?),
        };

        let instance = self.instance.clone().with_puller(puller).with_doubts(doubts);
        let (instance, said) = instance.in_step(mono);
        let decided = Self::decided(&work, instance, outcomes, batch);
        Ok(decided.with_next(Next::new().with_said(said)))
    }

    // What one turn does of one page. What was so when the page was asked for is held to again in each: the scope is followed, its cursor stands where the page begins, and the server is in the same epoch.
    fn take_page(
        &self,
        work: &mut Work<'_>,
        out: &PullOut,
        page: &PulledPage,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
    ) -> Result<TakenPage, Stopped> {
        let scope = page.scope();
        if let PullPlace::Settling { page: at, after } = out.place() {
            return Self::settle(work, reader, scope, at, Some(after), limits);
        }

        let known = work.followed().find_known(reader, scope)?;
        if known.is_some() || !self.instance.puller().follows(scope) {
            return Ok(TakenPage::passed(PageOutcome::Outside));
        }
        let Some(asked) = out.cursor(scope) else {
            return Ok(TakenPage::passed(PageOutcome::Stale).wanted());
        };
        let cursor = work.followed().find_cursor(reader, scope)?;
        let stands = cursor.as_ref().and_then(CursorRec::cursor) == asked;
        let of_epoch = self.answer.head().epoch()? == work.meta().server_epoch().unwrap_or("");
        if !stands || !of_epoch {
            return Ok(TakenPage::passed(PageOutcome::Stale).wanted());
        }

        match page.content() {
            PageContent::Unread => Ok(TakenPage::passed(PageOutcome::Unread)),
            PageContent::Reset => {
                let cursor = cursor.unwrap_or_else(|| {
                    CursorRec::unpulled(work.meta().handle().clone(), scope.clone())
                });
                work.followed_mut().put_cursor(cursor.rewound());
                Ok(TakenPage::written(PageOutcome::Reset).wanted())
            }
            PageContent::Gone => {
                let ended = Arrivals::new(work).end(reader, scope, KnownKind::Gone)?;
                Ok(TakenPage::ended(PageOutcome::Gone, ended))
            }
            PageContent::NotFound => {
                let ended = Arrivals::new(work).end(reader, scope, KnownKind::NotFound)?;
                Ok(TakenPage::ended(PageOutcome::NotFound, ended))
            }
            PageContent::Rows(rows) => self.take_rows(work, out, scope, rows, limits, reader),
        }
    }

    // The next rows of a page. The first of a boot decides whether it stages them beside those a view reads; the last moves the cursor, and with it all that turns on it.
    fn take_rows(
        &self,
        work: &mut Work<'_>,
        out: &PullOut,
        scope: &ScopeRef,
        page: &RowsPage,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
    ) -> Result<TakenPage, Stopped> {
        let PullPlace::Rows {
            page: at,
            from,
            filling,
        } = out.place()
        else {
            return Err(UnreadAnswer.into());
        };
        let cursor = work.followed().find_cursor(reader, scope)?;
        let filled = |cursor: &CursorRec| {
            let staged = cursor.staging_set();
            staged.unwrap_or_else(|| cursor.row_set()).generation()
        };
        if from > 0 && cursor.as_ref().map(filled) != filling {
            return Ok(TakenPage::passed(PageOutcome::Stale).wanted());
        }

        let mut cursor = cursor
            .unwrap_or_else(|| CursorRec::unpulled(work.meta().handle().clone(), scope.clone()));
        let boots = cursor.cursor().is_none();
        if from == 0 && boots && Followed::holds_rows(reader, &cursor)? {
            cursor = cursor.staged_afresh();
        }
        let filling = filled(&cursor);
        work.followed_mut().put_cursor(cursor);

        let to = page.count().min(from.saturating_add(limits.rows_per_turn()));
        let rows = self.answer.rows(page, from..to)?;
        Arrivals::new(work).take_rows(reader, scope, &rows)?;
        if to < page.count() {
            let place = PullPlace::Rows {
                page: at,
                from: to,
                filling: Some(filling),
            };
            return Ok(TakenPage::written(PageOutcome::Partial).going_on(place));
        }

        self.end_page(work, reader, scope, page)?;
        let settled = Self::settle(work, reader, scope, at, None, limits)?;
        // A product's rows may bring boards, each of which brings its tree and its overlay into the set.
        let settled = match (scope, page.count()) {
            (ScopeRef::Product(_), 1..) => settled.joining(),
            (_, _) => settled,
        };

        let mut arrivals = Arrivals::new(work);
        let seq = page.seq();
        let reset = arrivals.check_digest(reader, scope, seq, page.digest(), &self.app_version)?;
        Ok(match page.more() || reset {
            true => settled.wanted(),
            false => settled,
        })
    }

    // The page's last chunk is in: its cursor is the scope's, and a boot whose scan it ends shows its rows in place of the old.
    fn end_page(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        page: &RowsPage,
    ) -> Result<(), Stopped> {
        let Some(cursor) = work.followed().find_cursor(reader, scope)? else {
            return Ok(());
        };
        let staged = cursor.staging().is_some();
        let was_here = cursor.booted();
        let moved = cursor.moved(page.cursor().clone(), page.more());
        if staged && moved.staging().is_none() {
            work.followed_mut().replace(scope);
        }
        if !was_here && moved.booted() {
            work.followed_mut().arrive(scope);
        }
        work.followed_mut().put_cursor(moved);
        Ok(())
    }

    // The next few entries the page's cursor covers leave the queue.
    fn settle(
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        page: usize,
        after: Option<u64>,
        limits: &Limits,
    ) -> Result<TakenPage, Stopped> {
        let most = limits.settled_per_turn();
        match work.covering().settle(reader, scope, after, most)? {
            SettledThrough::All => Ok(TakenPage::written(PageOutcome::Applied)),
            SettledThrough::Entry(after) => {
                let place = PullPlace::Settling { page, after };
                Ok(TakenPage::written(PageOutcome::Unsettled).going_on(place))
            }
        }
    }
}

// What one turn did of a page: what became of it so far, whether it wrote, where the next turn goes on with it, and whether its scope is to be pulled again.
struct TakenPage {
    outcome: PageOutcome,
    wrote: bool,
    goes_on: Option<PullPlace>,
    wanted: bool,
    joins: bool,
    // The scopes that are no more by it.
    ended: Vec<ScopeRef>,
}

impl TakenPage {
    fn passed(outcome: PageOutcome) -> Self {
        Self {
            outcome,
            wrote: false,
            goes_on: None,
            wanted: false,
            joins: false,
            ended: Vec::new(),
        }
    }

    // The end of a scope, which is ignored where the replica knows better of it.
    fn ended(outcome: PageOutcome, ended: Vec<ScopeRef>) -> Self {
        if ended.is_empty() {
            return Self::passed(PageOutcome::Ignored);
        }

        Self {
            ended,
            ..Self::written(outcome)
        }
    }

    fn written(outcome: PageOutcome) -> Self {
        Self {
            wrote: true,
            ..Self::passed(outcome)
        }
    }

    fn going_on(self, place: PullPlace) -> Self {
        Self {
            goes_on: Some(place),
            ..self
        }
    }

    fn wanted(self) -> Self {
        Self {
            wanted: true,
            ..self
        }
    }

    // Its rows may bring other scopes into the set.
    fn joining(self) -> Self {
        Self {
            joins: true,
            ..self
        }
    }
}
