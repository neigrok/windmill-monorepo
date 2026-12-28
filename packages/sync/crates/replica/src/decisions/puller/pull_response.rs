use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::Json;
use sync_core::stamp::Stamp;

use crate::clock::ClockReading;
use crate::decisions::puller::pull::Pull;
use crate::decisions::renewal::Renewal;
use crate::errors::{BodyError, FrameFault, Stopped};
use crate::followed::covering::SettledThrough;
use crate::followed::scopes::Followed;
use crate::given::Given;
use crate::identity::Minted;
use crate::instance::puller::{PageOutcome, PullOut, PullPlace, Puller};
use crate::instance::request_wait::RequestWait;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::{CursorRec, DigestCheck};
use crate::model::device_meta::DeviceMeta;
use crate::model::references::RecordName;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::model::scope_records::KnownKind;
use crate::outcome::{Decided, DecidedAnswer, Next, PullTaken, Telemetry};
use crate::puller::pull_answer::{PageContent, PullAnswer, PulledPage, RowsPage};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::sender::server_answer::{ServerAnswer, UnreadAnswer};
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::key::RowSet;
use crate::store::selection::Selection;
use crate::store::slice::SliceReader;
use crate::views::view::{Records, ViewPart, ViewSource};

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

        // The binding a pull went under may stand no longer: another replica is active, or its person signed in since. An answer that was taken in already is heard again as one that nothing was asked for.
        let active = replicas
            .active()
            .filter(|meta| puller.out().is_none_or(|out| *out.binding() == meta.binding()));
        let Some(meta) = active else {
            let decided = Decided::new().with_answer(DecidedAnswer::Pulled(PullTaken::OfAnother));
            let puller = puller.with_out(None).wanting_every();
            return Ok(decided.with_instance(self.instance.clone().with_puller(puller)));
        };

        let out = puller.out().cloned();
        let out = out.unwrap_or_else(|| PullOut::new(meta.binding(), Vec::new()));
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
        let decided = decided.with_telemetry(work.telemetry().to_vec());
        let answer = DecidedAnswer::Pulled(PullTaken::Pages(outcomes));
        decided.with_answer(answer).with_instance(instance)
    }

    fn backoff(&self, wait: RequestWait) -> Result<RequestWait, Stopped> {
        let drawn = self.draws.first_chunk::<{ RequestWait::DRAWS }>();
        let drawn = drawn.ok_or(Stopped::LackingDraws(RequestWait::DRAWS))?;
        Ok(wait.backoff(self.moment.mono(), self.live, *drawn))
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

            let wait = self.backoff(*puller.wait())?;
            let puller = puller.unanswered().with_wait(wait).with_faults(faults);
            let instance = self.instance.clone().with_puller(puller);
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
            false => self.backoff(*puller.wait())?,
        };
        let puller = puller.taken(mono).with_wait(wait).wanting(&unsaid);
        let instance = self.instance.clone().with_puller(puller);
        Ok(Self::decided(&work, instance, outcomes, batch))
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
            PageContent::Gone => self.end(work, reader, scope, KnownKind::Gone, PageOutcome::Gone),
            PageContent::NotFound => self.end(
                work,
                reader,
                scope,
                KnownKind::NotFound,
                PageOutcome::NotFound,
            ),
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
        for ended in work.followed_mut().receive(reader, scope, &rows)? {
            work.end_scope(reader, &ended)?;
        }
        work.observe(&Self::stamps(work, scope, &rows)?);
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

        let reset = self.check_digest(work, reader, scope, page)?;
        Ok(match page.more() || reset {
            true => settled.wanted(),
            false => settled,
        })
    }

    fn stamps(work: &Work<'_>, scope: &ScopeRef, rows: &[Json]) -> Result<Vec<Stamp>, Stopped> {
        let row_set = RowSet::new(work.meta().handle().clone(), scope.clone(), 0);
        let rows = rows.iter().map(|row| ConfirmedRow::new(row_set.clone(), work.registry(), row));
        let rows = rows.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;
        Ok(rows.iter().flat_map(ConfirmedRow::stamps).collect())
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
        let moved = cursor.moved(page.cursor().clone(), page.more());
        if staged && moved.staging().is_none() {
            work.followed_mut().replace(scope);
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

    // At the scope's head its rows are held against the server's by their digest. It answers whether the scope is to be read anew.
    fn check_digest(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        page: &RowsPage,
    ) -> Result<bool, Stopped> {
        let cursor = work.followed().find_cursor(reader, scope)?;
        let Some(cursor) = cursor.filter(|cursor| cursor.stands_at(page.seq())) else {
            return Ok(false);
        };

        let (checked, check) = cursor.checked(page.digest(), &self.app_version);
        let reset = checked.cursor().is_none();
        work.followed_mut().put_cursor(checked);
        if check == DigestCheck::Mismatched {
            let kind = match scope {
                ScopeRef::Product(_) | ScopeRef::Device(_) => "product",
                ScopeRef::Tree(_) => "tree",
                ScopeRef::Overlay(_) => "overlay",
            };
            let seq = page.seq();
            work.report(Telemetry::DigestMismatch { kind, seq });
        }
        Ok(reset)
    }

    // The server says a scope is no more, or that it finds none. A product's scope never ends, and a tree whose record the replica holds alive, or is about to send, is there or soon will be: the word was written before that reached the server.
    fn end(
        &self,
        work: &mut Work<'_>,
        reader: &mut SliceReader<'_>,
        scope: &ScopeRef,
        kind: KnownKind,
        outcome: PageOutcome,
    ) -> Result<TakenPage, Stopped> {
        let (ScopeRef::Tree(tree) | ScopeRef::Overlay(tree)) = scope else {
            return Ok(TakenPage::passed(PageOutcome::Ignored));
        };
        if kind == KnownKind::NotFound
            && (Pull::awaits_create(work, reader, scope)?
                || Self::holds_governor(work, reader, &RecordId::named(tree.as_str()))?)
        {
            return Ok(TakenPage::passed(PageOutcome::Ignored));
        }

        let overlay = match (scope, work.meta().state()) {
            (ScopeRef::Tree(tree), ReplicaState::Bound(_)) => Some(ScopeRef::Overlay(tree.clone())),
            (_, _) => None,
        };
        let ended: BTreeSet<ScopeRef> = [scope.clone()].into_iter().chain(overlay).collect();
        for scope in &ended {
            if work.followed().find_known(reader, scope)? != Some(KnownKind::Gone) {
                work.followed_mut().learn(scope, kind);
            }
            work.followed_mut().forget(scope);
            work.end_scope(reader, scope)?;
        }
        Ok(TakenPage::written(outcome))
    }

    // Whether the record that governs a tree is alive as it is drawn or as it is stored.
    fn holds_governor(
        work: &Work<'_>,
        reader: &mut SliceReader<'_>,
        tree: &RecordId,
    ) -> Result<bool, Stopped> {
        let registry = work.registry();
        let governor = registry.governor().map(|governor| registry.type_decl_by_id(governor));
        let Some((governor, product)) =
            governor.and_then(|governor| Some((governor, governor.scope().product()?)))
        else {
            return Ok(false);
        };

        let scope = ScopeRef::Product(registry.product(product).name().clone());
        let name = RecordName::new(governor.name(), tree.clone());
        let part = ViewPart::Named(BTreeSet::from([name.clone()]));
        let handle = work.meta().handle();
        let source = ViewSource::read(reader, registry, handle, &scope, &part)?;
        let writings: Vec<Selection> =
            part.writings(handle, &scope).into_iter().map(Selection::new).collect();
        let queue = Queue::select(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let records = Records::new(registry, &source, &queue);
        let views = [records.drawn(&name), records.stored(&name)];
        Ok(views.into_iter().flatten().any(|record| record.is_alive()))
    }
}

// What one turn did of a page: what became of it so far, whether it wrote, where the next turn goes on with it, and whether its scope is to be pulled again.
struct TakenPage {
    outcome: PageOutcome,
    wrote: bool,
    goes_on: Option<PullPlace>,
    wanted: bool,
    joins: bool,
}

impl TakenPage {
    fn passed(outcome: PageOutcome) -> Self {
        Self {
            outcome,
            wrote: false,
            goes_on: None,
            wanted: false,
            joins: false,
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
