use sync_core::cursor::Cursor;
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;
use sync_core::seq::Seq;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::followed::covering::SettledThrough;
use crate::given::Given;
use crate::instance::puller::Puller;
use crate::instance::request_wait::RequestWait;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::replica_meta::{Binding, Replicas};
use crate::model::scope_records::KnownKind;
use crate::outcome::{Decided, DecidedAnswer, FrameTaken, Next};
use crate::puller::arrivals::Arrivals;
use crate::puller::server_frame::{ScopeChange, ScopeFrame, ScopeWord, ServerFrame};
use crate::queue::value::Queue;
use crate::sender::work::Work;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// One message of the live socket, in one turn. A change that follows on what the device holds is applied as it stands, where one turn takes all its rows. Any other calls for a pull of its scope, which brings the same and all that was missed.
#[derive(Clone, Debug)]
pub struct Frame {
    app_version: Box<str>,
    bytes: Vec<u8>,
    // The binding its socket was opened under, where its host says one.
    opened_under: Option<Binding>,
    instance: Instance,
    moment: ClockReading,
    draws: Vec<u8>,
}

impl Frame {
    pub const NAME: &'static str = "frame";

    pub fn new(
        app_version: &str,
        bytes: Vec<u8>,
        opened_under: Option<Binding>,
        instance: Instance,
        moment: ClockReading,
    ) -> Self {
        Self {
            app_version: app_version.into(),
            bytes,
            opened_under,
            instance,
            moment,
            draws: Vec::new(),
        }
    }

    pub(crate) fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.draws.extend_from_slice(drawn);
        self
    }

    // The version of the app and the binding, with the frame's bytes apart.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["appVersion", "binding"]));
        let members = members.ok_or(FrameFault::shape("args", "an app's version and a binding"))?;
        let app_version = members.get("appVersion").and_then(Json::as_str);
        let app_version = app_version.ok_or(FrameFault::shape("args.appVersion", "a version"))?;
        let opened_under = match members.get("binding") {
            Some(binding) => Binding::planned(Some(binding))?,
            None => None,
        };
        let bytes = given.take_body()?;
        let instance = given.take_instance()?;
        let moment = given.take_moment()?;

        let frame = Self::new(app_version, bytes, opened_under, instance, moment);
        Ok(frame.with_draws(&given.take_draws()?))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let nothing = |taken: FrameTaken| {
            let decided = Decided::new().with_answer(DecidedAnswer::Frame(taken));
            decided.with_instance(self.instance.clone())
        };
        let ServerFrame::Scope(frame) = ServerFrame::new(registry, &self.bytes)? else {
            return Ok(nothing(FrameTaken::Ignored));
        };
        let replicas = Replicas::read(reader, registry)?.ok_or(Stopped::Lacking)?;
        let stands = |binding: &Binding| {
            self.opened_under.as_ref().is_none_or(|opened_under| opened_under == binding)
        };
        let Some(meta) = replicas.active().filter(|meta| stands(&meta.binding())) else {
            return Ok(nothing(FrameTaken::Outside));
        };

        let actor = self.instance.actor().get();
        let queue = Queue::new(Vec::new());
        let mut work = Work::new(registry, meta.clone(), &queue, actor, self.moment.wall());
        if frame.is_of_another(meta.binding().account()) {
            work.put_meta(work.meta().clone().paused());
            work.offload(batch);
            let puller = self.instance.puller().clone().slept();
            let instance = self.instance.clone().with_puller(puller);
            return Ok(nothing(FrameTaken::Paused).with_instance(instance));
        }

        // The server keeps nothing of a scope it just ended, whatever the replica makes of the word.
        let mono = self.moment.mono();
        let instance = self.instance.clone();
        let instance = match frame.ends() {
            true => {
                let live = instance.live().clone().dropped(frame.scope());
                let doubts = instance.doubts().clone();
                let doubts = doubts.followed(&live.following(), mono);
                instance.with_live(live).with_doubts(doubts)
            }
            false => instance,
        };

        let puller = instance.puller().clone();
        let (taken, puller) = self.take(&mut work, &frame, puller, limits, reader)?;
        let doubts = instance.doubts().clone();
        let doubts = match taken {
            FrameTaken::Applied => doubts.answered(frame.scope()),
            FrameTaken::Ignored => {
                let drawn = self.draws.first_chunk::<{ RequestWait::DRAWS }>();
                let drawn = drawn.ok_or(Stopped::LackingDraws(RequestWait::DRAWS))?;
                doubts.ended(frame.scope(), mono, *drawn)
            }
            FrameTaken::Outside
            | FrameTaken::Gone
            | FrameTaken::NotFound
            | FrameTaken::Pull
            | FrameTaken::Paused => doubts,
        };

        work.offload(batch);
        let (instance, said) = instance.with_puller(puller).with_doubts(doubts).in_step(mono);
        let decided = Decided::new().with_change(work.change());
        let decided = decided.with_telemetry(work.telemetry().to_vec());
        let decided = decided.with_answer(DecidedAnswer::Frame(taken)).with_instance(instance);
        Ok(decided.with_next(Next::new().with_said(said)))
    }

    // What becomes of a frame of the replica's own account, and the puller after it.
    fn take(
        &self,
        work: &mut Work<'_>,
        frame: &ScopeFrame,
        puller: Puller,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
    ) -> Result<(FrameTaken, Puller), Stopped> {
        let scope = frame.scope();
        let known = work.followed().find_known(reader, scope)?;
        if known.is_some() || !puller.follows(scope) {
            return Ok((FrameTaken::Outside, puller));
        }

        // A page of the scope is on its way, and nothing comes between its rows: the scope is pulled once more after it.
        if puller.out().is_some_and(|out| out.cursor(scope).is_some()) {
            return Ok((
                FrameTaken::Pull,
                puller.wanting(std::slice::from_ref(scope)),
            ));
        }

        let (kind, taken) = match frame.word() {
            ScopeWord::Change(change) => {
                return self.apply(work, scope, change, puller, limits, reader);
            }
            ScopeWord::Gone => (KnownKind::Gone, FrameTaken::Gone),
            ScopeWord::NotFound => (KnownKind::NotFound, FrameTaken::NotFound),
        };
        let ended = Arrivals::new(work).end(reader, scope, kind)?;
        match ended.is_empty() {
            true => Ok((FrameTaken::Ignored, puller)),
            false => Ok((taken, puller.parted(&ended))),
        }
    }

    // A change is applied where it is the very next one after the rows the device holds whole, as a page of it would be.
    fn apply(
        &self,
        work: &mut Work<'_>,
        scope: &ScopeRef,
        change: &ScopeChange,
        puller: Puller,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
    ) -> Result<(FrameTaken, Puller), Stopped> {
        let mono = self.moment.mono();
        let cursor = work.followed().find_cursor(reader, scope)?;
        let next = cursor.as_ref().and_then(|cursor| cursor.stands_whole()?.checked_add(1));
        let of_epoch = work.meta().server_epoch() == Some(change.epoch());
        // More rows than one turn takes are left to a pull, as those the server leaves out for their size: a message is one turn.
        let rows = change.rows().filter(|rows| rows.len() <= limits.rows_per_turn());
        let (Some(rows), Some(seq), true) = (
            rows,
            Seq::new(change.seq()),
            of_epoch && next == Some(change.seq()),
        ) else {
            return Ok((FrameTaken::Pull, puller.called(scope, mono)));
        };

        Arrivals::new(work).take_rows(reader, scope, rows)?;
        if let Some(cursor) = work.followed().find_cursor(reader, scope)? {
            let moved = cursor.moved(Cursor::live(change.epoch(), seq, None), false);
            work.followed_mut().put_cursor(moved);
        }
        let settled = work.covering().settle(reader, scope, None, limits.settled_per_turn())?;
        let mut arrivals = Arrivals::new(work);
        let reset =
            arrivals.check_digest(reader, scope, seq.get(), change.digest(), &self.app_version)?;

        // The rest of what it covers goes with the scope's next pull, and a product's rows may bring boards.
        let puller = match (settled, reset) {
            (SettledThrough::All, false) => puller,
            (SettledThrough::Entry(_), _) | (SettledThrough::All, true) => {
                puller.called(scope, mono)
            }
        };
        let puller = match (scope, rows.is_empty()) {
            (ScopeRef::Product(_), false) => puller.joining(),
            (_, _) => puller,
        };
        Ok((FrameTaken::Applied, puller))
    }
}
