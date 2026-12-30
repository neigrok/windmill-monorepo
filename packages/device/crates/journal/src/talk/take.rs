use std::mem;

use device_ai::ids::CallId;
use device_ai::live::{LiveCode, LiveMessage, LiveResult};
use device_ai::refusals::CallRefusal;
use device_ai::words::Words;
use device_kit::day::EpochMillis;
use product_journal::day::Day;
use product_journal::document::Source;
use product_journal::page::Page;

use crate::talk::desk::{Belief, StepDesk};
use crate::talk::mark::{PageDigest, TakeMark};
use crate::talk::passage::{Passage, ShownPage};
use crate::talk::pause_rule::{Energy, PauseRule};
use crate::talk::recovery::{AwaitedResults, ReadWords};
use crate::talk::session::{Session, StoredPart};
use crate::talk::spoken_save::{HeldPage, SpokenSave};
use crate::talk::step::{Deadline, DeadlineKind, StepMoment, TakePhase};

// Whether the phone listens from the touch on, or only once the service does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    Slow,
    Quick,
}

// What first ended a take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndCause {
    Person,
    Limit,
    DayEnd,
    LeftFront,
    Microphone,
    Capture,
    PageFull,
    // Before the service had begun to listen.
    Refused,
    Service,
    // A connection was lost, and no other came in its place.
    Bridge,
    Defect,
}

// How a take ended, without a word of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakeEnd {
    cause: EndCause,
    code: Option<LiveCode>,
    is_heard: bool,
    turns: usize,
    commits: usize,
    bridges: usize,
}

impl TakeEnd {
    pub fn cause(self) -> EndCause {
        self.cause
    }

    // The last one the service or its door gave.
    pub fn code(self) -> Option<LiveCode> {
        self.code
    }

    // Whether its last session was heard to its end.
    pub fn is_heard(self) -> bool {
        self.is_heard
    }

    pub fn turns(self) -> usize {
        self.turns
    }

    pub fn commits(self) -> usize {
        self.commits
    }

    pub fn bridges(self) -> usize {
        self.bridges
    }
}

// The page an ended take found, to be put back as long as the page is as the take or its recovery left it.
#[derive(Clone, Debug)]
pub struct TakeUndo {
    found: Page,
    left: Words,
    calls: Vec<CallId>,
}

impl TakeUndo {
    // The take's own page, as one of its recovery's saves leaves it.
    pub fn move_over(&mut self, page: &Page) {
        self.left = Words::new(page.document().body().to_owned());
    }

    pub fn found(&self) -> &Page {
        &self.found
    }

    pub fn calls(&self) -> &[CallId] {
        &self.calls
    }

    pub fn is_offered(&self) -> bool {
        self.left.as_str() != self.found.document().body()
    }

    pub fn is_over(&self, held: &HeldPage) -> bool {
        self.left.as_str() == held.text()
    }

    // The page as it was found, over the one that stands there.
    pub fn save(&self, held: &HeldPage) -> SpokenSave {
        let found = self.found.document();
        let typed = held.page().with_joined_body(found.body().to_owned());
        let typed = typed.with_source(found.source());

        let save = SpokenSave::new(typed, held.page().clone(), None);
        save.only_over(PageDigest::new(self.left.as_str()))
    }
}

// What a take believes the store to hold of it.
#[derive(Clone, Debug)]
pub struct TakeStored {
    pressed_at: EpochMillis,
    parts: Vec<StoredPart>,
    written: Page,
    has_written: bool,
}

impl TakeStored {
    pub fn is_of(&self, take: &Take) -> bool {
        self.pressed_at == take.pressed_at
    }
}

#[derive(Debug)]
struct Frame {
    number: u64,
    energy: Energy,
}

// What is captured while no session can take it, and whether the end is to follow it.
#[derive(Debug, Default)]
struct Kept {
    frames: Vec<Frame>,
    is_end_owed: bool,
}

// A session was lost, and the next has not begun to listen.
#[derive(Clone, Copy, Debug)]
struct Bridge {
    ends_at: EpochMillis,
    // Another of the person's calls is under way, so this one is tried again a little later.
    retry_at: Option<EpochMillis>,
    refusal: Option<LiveCode>,
}

// The page and each session's part of it, as the next save writes them.
struct Writing {
    // None where the mark alone changes.
    page: Option<Page>,
    parts: Vec<Words>,
}

// One use of Talk, from its press until its last words are saved.
#[derive(Debug)]
pub struct Take {
    phase: TakePhase,
    opening: Opening,
    pressed_at: EpochMillis,
    offset_seconds: i32,
    // Of its press, on whose page its words stand.
    day: Day,
    is_microphone_open: bool,
    captured: u64,
    // The page before the take, whose text its words follow.
    found: Page,
    // The page as the take last saved it, or as it found it.
    written: Page,
    has_written: bool,
    is_page_full: bool,
    // The text that is shown once it has ended.
    left: Words,
    sessions: Vec<Session>,
    results: AwaitedResults,
    bridge: Option<Bridge>,
    bridges: usize,
    kept: Kept,
    end_sent_at: Option<EpochMillis>,
    cause: Option<EndCause>,
    code: Option<LiveCode>,
    offer: Option<TakeUndo>,
}

impl Take {
    const LONGEST: i64 = 600_000;
    pub const FRAME: i64 = 100;
    // From its press, and a check before it has as long.
    pub const OPEN_WAIT: i64 = 15_000;
    pub const BRIDGE_WAIT: i64 = 10_000;
    const MOST_BRIDGES: usize = 3;
    const BRIDGE_RETRY: i64 = 2_000;
    const END_WAIT: i64 = 15_000;
    // Before midnight, so that the last save stands on its own day though the phone wakes late.
    const DAY_MARGIN: i64 = 5_000;
    const DAY: i64 = 86_400_000;

    pub fn new(now: StepMoment, opening: Opening, desk: &mut StepDesk<'_>) -> Take {
        let found = desk.held().page().clone();
        let mut take = Take {
            phase: TakePhase::Connecting,
            opening,
            pressed_at: now.at(),
            offset_seconds: now.offset_seconds(),
            day: found.day(),
            is_microphone_open: false,
            captured: 0,
            written: found.clone(),
            left: Words::new(found.document().body().to_owned()),
            found,
            has_written: false,
            is_page_full: false,
            sessions: Vec::new(),
            results: AwaitedResults::default(),
            bridge: None,
            bridges: 0,
            kept: Kept::default(),
            end_sent_at: None,
            cause: None,
            code: None,
            offer: None,
        };

        if let Some(refusal) = take.refusal(now.at()) {
            take.stop(refusal, None);
            return take;
        }

        match opening {
            Opening::Slow => take.begin(now.at(), desk),
            Opening::Quick => take.open_microphone(desk),
        }
        take
    }

    pub fn phase(&self) -> TakePhase {
        self.phase
    }

    pub fn pressed_at(&self) -> EpochMillis {
        self.pressed_at
    }

    pub fn has_ended(&self) -> bool {
        self.phase == TakePhase::Ended
    }

    pub fn has_sessions(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn keep_offset(&mut self, offset_seconds: i32) {
        self.offset_seconds = offset_seconds;
    }

    // It listens already, and whether it may begin is still being asked.
    pub fn awaits_check(&self) -> bool {
        self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()
    }

    // Until then nothing of it has reached the service.
    pub fn has_started(&self) -> bool {
        self.sessions.first().is_some_and(Session::has_started)
    }

    pub fn is_microphone_open(&self) -> bool {
        self.is_microphone_open
    }

    // How many frames it has heard, the last of which has this number.
    pub fn captured(&self) -> u64 {
        self.captured
    }

    pub fn ended(&self) -> Option<TakeEnd> {
        let cause = self.cause.filter(|_| self.has_ended())?;

        Some(TakeEnd {
            cause,
            code: self.code,
            is_heard: self.sessions.last().is_some_and(Session::is_whole),
            turns: self.sessions.iter().map(Session::turns_with_words).sum(),
            commits: self.sessions.iter().map(Session::commits).sum(),
            bridges: self.bridges,
        })
    }

    // Once it has ended. Whoever takes it keeps it.
    pub fn take_offer(&mut self) -> Option<TakeUndo> {
        self.offer.take()
    }

    // The words of a take end with the day they are spoken on, and it begins neither shortly before that nor on a page without room for one more.
    fn refusal(&self, at: EpochMillis) -> Option<EndCause> {
        if at >= self.last_end_at() {
            return Some(EndCause::DayEnd);
        }

        let opening = Passage::new(self.found.document().body(), Vec::new()).opening();
        let has_room = opening.is_empty() || opening.len() < Page::MAX_BODY_BYTES;
        (!has_room).then_some(EndCause::PageFull)
    }

    fn day_ends_at(&self) -> EpochMillis {
        let days = self.day.days_since(Day::EPOCH) + 1;
        let midnight = days * Take::DAY - i64::from(self.offset_seconds) * 1_000;

        EpochMillis::new(midnight - Take::DAY_MARGIN)
    }

    fn longest_until(&self) -> EpochMillis {
        self.pressed_at.plus_millis(Take::LONGEST)
    }

    // It ends by itself then, if nothing ends it before.
    pub fn ends_by(&self) -> EpochMillis {
        self.longest_until().min(self.last_end_at())
    }

    // The last instant it may be ended at and still wait for its last words.
    fn last_end_at(&self) -> EpochMillis {
        self.day_ends_at().plus_millis(-Take::END_WAIT)
    }

    // The check of a quick take has come. It reads its page only now, as a slow one does at its press.
    pub fn hear_check(&mut self, may_begin: bool, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if !may_begin {
            return self.come_to_nothing(EndCause::Refused, None, desk);
        }

        self.read_page(desk.held());
        match self.refusal(at) {
            Some(refusal) => self.come_to_nothing(refusal, None, desk),
            None => self.begin(at, desk),
        }
    }

    fn read_page(&mut self, held: &HeldPage) {
        self.found = held.page().clone();
        self.written = self.found.clone();
        self.left = Words::new(held.text().to_owned());
    }

    fn begin(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if !self.open_session(at, desk) {
            return self.come_to_nothing(EndCause::Defect, None, desk);
        }

        desk.save(SpokenSave::mark_alone(self.day, Some(self.mark())));
    }

    // False where the phone has no name for one more call.
    fn open_session(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) -> bool {
        let Some(call) = desk.mint() else {
            return false;
        };

        desk.open_door(&call);
        self.sessions.push(Session::new(call, at));
        true
    }

    fn open_microphone(&mut self, desk: &mut StepDesk<'_>) {
        desk.open_microphone();
        self.is_microphone_open = true;
    }

    fn close_microphone(&mut self, desk: &mut StepDesk<'_>) {
        if self.is_microphone_open {
            desk.close_microphone();
        }
        self.is_microphone_open = false;
    }

    fn close_door(&self, desk: &mut StepDesk<'_>) {
        let last = self.sessions.last();
        if let Some(session) = last.filter(|session| session.is_door_open()) {
            desk.close_door(session.call());
        }
    }

    // It ends before the service began to listen, so nothing it captured was sent and none of it stays.
    fn come_to_nothing(
        &mut self,
        cause: EndCause,
        code: Option<LiveCode>,
        desk: &mut StepDesk<'_>,
    ) {
        self.close_microphone(desk);
        if self.kept.is_end_owed {
            // The person ended it over words that are lost with it, so what lost them is told.
            self.cause = None;
        }
        self.kept = Kept::default();

        if self.has_sessions() {
            self.close_door(desk);
            desk.save(SpokenSave::mark_alone(self.day, None));
        }
        self.stop(cause, code);
    }

    fn stop(&mut self, cause: EndCause, code: Option<LiveCode>) {
        self.blame(cause, code);
        self.phase = TakePhase::Ended;
    }

    // The first cause stays, and the last code.
    fn blame(&mut self, cause: EndCause, code: Option<LiveCode>) {
        self.cause = self.cause.or(Some(cause));
        self.code = code.or(self.code);
    }

    fn mark(&self) -> TakeMark {
        let opening = Passage::new(self.found.document().body(), Vec::new());
        let digest = PageDigest::new(self.written.document().body());
        let sessions = self.sessions.iter().map(Session::marked).collect();

        TakeMark::new(self.day, opening.head().len(), digest, sessions)
    }

    // None where the page has no room for it. Once all the words of a saved passage are gone, the page is again as it was found.
    fn writing(&self) -> Option<Writing> {
        let found = self.found.document();
        let sessions = self.sessions.iter().map(|session| match self.is_page_full {
            true => session.words_on_full_page(),
            false => session.words(),
        });
        let passage = Passage::new(found.body(), sessions.collect());

        let page = match passage.page() {
            Some(text) => Some(self.found.with_body(text).ok()?.with_source(Source::Spoken)),
            None if self.written != self.found => Some(self.found.clone()),
            None => None,
        };
        Some(Writing {
            page,
            parts: passage.saved_parts(),
        })
    }

    fn save(&mut self, writing: Writing, is_mark_cleared: bool, desk: &mut StepDesk<'_>) {
        let parts = self.sessions.iter_mut().zip(writing.parts);
        let before = Belief::Take(TakeStored {
            pressed_at: self.pressed_at,
            parts: parts.map(|(session, words)| session.store(words)).collect(),
            written: self.written.clone(),
            has_written: self.has_written,
        });

        let typed_over = self.written.clone();
        if let Some(page) = &writing.page {
            self.written = page.clone();
            self.has_written = true;
            self.left = Words::new(page.document().body().to_owned());
        }

        let mark = (!is_mark_cleared).then(|| self.mark());
        let save = match writing.page {
            Some(page) => SpokenSave::new(page, typed_over, mark),
            None => SpokenSave::mark_alone(self.day, mark),
        };
        desk.save_over(save, before);
    }

    // Unsettled words stand only where a take still listens or waits. After it, its page is lit while it is as the take left it.
    pub fn shown(&self, held: &HeldPage) -> ShownPage {
        if self.opening == Opening::Quick && self.sessions.is_empty() {
            return ShownPage::new(Words::new(held.text().to_owned()), None);
        }

        let sessions = self.sessions.iter().map(Session::shown_words);
        let passage = Passage::new(self.found.document().body(), sessions.collect());
        if !self.has_ended() && !self.is_page_full {
            return passage.shown();
        }

        let is_as_written = self.left.as_str() == self.written.document().body();
        let range = passage.range_in(self.left.as_str()).filter(|_| is_as_written);
        ShownPage::new(self.left.clone(), range)
    }

    pub fn deadline(&self) -> Option<Deadline> {
        let is_running = match self.phase {
            TakePhase::Connecting | TakePhase::Listening | TakePhase::Bridging => true,
            TakePhase::Ending => false,
            TakePhase::Ended => return None,
        };
        // A quick take keeps no more than the service reads at once when it begins to listen.
        let open_wait = match self.opening {
            Opening::Slow => Take::OPEN_WAIT,
            Opening::Quick => Take::BRIDGE_WAIT,
        };
        let open_wait = self.pressed_at.plus_millis(open_wait);
        let bridge_wait = self.bridge.map(|bridge| bridge.ends_at);
        let bridge_retry = self.bridge.and_then(|bridge| bridge.retry_at);
        let end_wait = self.end_sent_at.map(|sent| sent.plus_millis(Take::END_WAIT));

        let standing = [
            (is_running.then(|| self.last_end_at()), DeadlineKind::DayEnd),
            (
                is_running.then(|| self.longest_until()),
                DeadlineKind::LongestTake,
            ),
            (
                (!self.has_started()).then_some(open_wait),
                DeadlineKind::OpenWait,
            ),
            (bridge_wait, DeadlineKind::BridgeWait),
            (
                end_wait.map(|end| end.min(self.day_ends_at())),
                DeadlineKind::EndWait,
            ),
            (bridge_retry, DeadlineKind::BridgeRetry),
        ];
        let standing =
            standing.into_iter().filter_map(|(at, kind)| at.map(|at| Deadline::new(at, kind)));
        standing.chain(self.results.deadline()).min()
    }

    pub fn meet(&mut self, deadline: Deadline, desk: &mut StepDesk<'_>) {
        let at = deadline.at();

        match deadline.kind() {
            DeadlineKind::DayEnd => self.end(at, EndCause::DayEnd, desk),
            DeadlineKind::LongestTake => self.end(at, EndCause::Limit, desk),
            DeadlineKind::OpenWait => self.come_to_nothing(EndCause::Refused, None, desk),
            DeadlineKind::ResultAgain => self.results.read_due(at, desk),
            DeadlineKind::BridgeRetry => {
                if let Some(bridge) = &mut self.bridge {
                    bridge.retry_at = None;
                    bridge.refusal = None;
                }
                if let Some(session) = self.sessions.last_mut() {
                    session.open_door();
                    desk.open_door(session.call());
                }
            }
            DeadlineKind::BridgeWait => {
                let refusal = self.bridge.and_then(|bridge| bridge.refusal);
                self.close_door(desk);
                self.give_up_bridge(refusal, desk);
            }
            DeadlineKind::EndWait => {
                self.close_door(desk);
                self.lose_last();
                self.finish(desk);
            }
            DeadlineKind::GivenUp => {}
        }
    }

    pub fn capture(&mut self, energy: Energy, desk: &mut StepDesk<'_>) {
        if !self.is_microphone_open {
            return;
        }

        self.captured += 1;
        let frame = Frame {
            number: self.captured,
            energy,
        };
        if self.phase == TakePhase::Listening {
            return self.send(frame, desk);
        }
        self.kept.frames.push(frame);
    }

    fn send(&mut self, frame: Frame, desk: &mut StepDesk<'_>) {
        desk.send_audio(frame.number);

        let last = self.sessions.last_mut();
        if last.is_some_and(|session| session.commits_after(frame.energy)) {
            desk.send_commit();
        }
    }

    fn session(&mut self, call: &CallId) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|session| session.call() == call)
    }

    // The session that a message or a loss is of, or none where it is an earlier one's or nobody listens to it any more.
    fn heard_session(&mut self, call: &CallId) -> Option<&mut Session> {
        let is_last = self.sessions.last().is_some_and(|session| session.call() == call);
        if self.has_ended() || !is_last {
            return None;
        }

        self.session(call).filter(|session| session.is_heard())
    }

    pub fn hear(
        &mut self,
        call: &CallId,
        message: LiveMessage,
        at: EpochMillis,
        desk: &mut StepDesk<'_>,
    ) {
        let Some(session) = self.heard_session(call) else {
            return;
        };
        session.hear_at(at);

        match message {
            LiveMessage::Started => self.start(at, desk),
            LiveMessage::Text { turn, more } => session.add(turn, more),
            LiveMessage::Turn { turn, words } => {
                session.settle(turn, words);
                self.save_turn(at, desk);
            }
            LiveMessage::Ended { code, words } => self.hear_last(call, code, words, at, desk),
            LiveMessage::Failed { code, words } => {
                self.hear_last(call, Some(code), words, at, desk);
            }
        }
    }

    // The service listens now: to a slow take from here on, to any other from what was kept for it.
    fn start(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        let is_first = self.sessions.len() == 1;
        let Some(session) = self.sessions.last_mut() else {
            return;
        };
        if session.has_started() {
            return self.break_off(desk);
        }
        session.start();
        self.bridge = None;

        if is_first && self.opening == Opening::Slow {
            self.open_microphone(desk);
            self.phase = TakePhase::Listening;
            return;
        }

        let kept = mem::take(&mut self.kept);
        for frame in kept.frames {
            self.send(frame, desk);
        }
        match kept.is_end_owed {
            true => self.send_end(at, desk),
            false => self.phase = TakePhase::Listening,
        }
    }

    fn save_turn(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if self.is_page_full {
            return;
        }

        match self.writing() {
            Some(writing) => self.save(writing, false, desk),
            None => {
                self.is_page_full = true;
                self.end(at, EndCause::PageFull, desk);
            }
        }
    }

    fn hear_last(
        &mut self,
        call: &CallId,
        code: Option<LiveCode>,
        words: Words,
        at: EpochMillis,
        desk: &mut StepDesk<'_>,
    ) {
        let has_started = self.session(call).is_some_and(|session| session.has_started());
        if !has_started {
            return self.be_refused(code, at, desk);
        }
        self.place(call, words);

        let is_failure = code == Some(LiveCode::ProviderFailed);
        if is_failure && self.phase == TakePhase::Listening {
            return self.bridge_failure(at, desk);
        }
        self.blame(EndCause::Service, code);
        self.finish(desk);
    }

    // All the words of a session, in the place of its turns. Its part stays as it is stored where the page has no room for them.
    fn place(&mut self, call: &CallId, words: Words) {
        if let Some(session) = self.session(call) {
            session.end_with(words);
        }

        let has_room = self.writing().is_some();
        if let Some(session) = self.session(call).filter(|_| !has_room) {
            session.end_as_stored();
        }
    }

    // The service would not take the session. Another call of the person's may only just be ending, so a bridge tries once more.
    fn be_refused(&mut self, code: Option<LiveCode>, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if let Some(session) = self.sessions.last_mut() {
            session.find_door_shut();
        }
        if !self.has_started() {
            return self.come_to_nothing(EndCause::Refused, code, desk);
        }

        let another_call = LiveCode::Refused(CallRefusal::ConcurrencyExhausted);
        match &mut self.bridge {
            Some(bridge) if code == Some(another_call) => {
                bridge.refusal = code;
                bridge.retry_at = Some(at.plus_millis(Take::BRIDGE_RETRY));
            }
            Some(_) | None => self.give_up_bridge(code, desk),
        }
    }

    // No session comes in the lost one's place, so the take ends with the words it has.
    fn give_up_bridge(&mut self, code: Option<LiveCode>, desk: &mut StepDesk<'_>) {
        if let Some(session) = self.sessions.last_mut() {
            session.give_up();
        }

        self.blame(EndCause::Bridge, code);
        self.finish(desk);
    }

    pub fn hear_unopened(&mut self, call: &CallId, code: LiveCode, desk: &mut StepDesk<'_>) {
        let session = self.heard_session(call).filter(|session| !session.has_started());
        let Some(session) = session else {
            return;
        };
        session.find_door_shut();

        if !self.has_started() {
            return self.come_to_nothing(EndCause::Refused, Some(code), desk);
        }
        self.give_up_bridge(Some(code), desk);
    }

    pub fn hear_unreadable(&mut self, call: &CallId, desk: &mut StepDesk<'_>) {
        if self.heard_session(call).is_some() {
            self.break_off(desk);
        }
    }

    // The service broke its own rules. What was heard is saved, and its mark stays for a recovery.
    fn break_off(&mut self, desk: &mut StepDesk<'_>) {
        if !self.has_started() {
            return self.come_to_nothing(EndCause::Defect, None, desk);
        }

        if let Some(session) = self.sessions.last() {
            desk.close_door(session.call());
        }
        self.lose_last();
        self.blame(EndCause::Defect, None);
        self.finish(desk);
    }

    fn lose_last(&mut self) {
        if let Some(session) = self.sessions.last_mut() {
            session.lose();
        }
    }

    pub fn hear_lost(&mut self, call: &CallId, at: EpochMillis, desk: &mut StepDesk<'_>) {
        let Some(session) = self.heard_session(call) else {
            return;
        };
        session.lose();

        if !self.has_started() {
            return self.come_to_nothing(EndCause::Refused, None, desk);
        }
        if self.end_sent_at.is_some() {
            return self.finish(desk);
        }
        self.bridge_loss(call, at, desk);
    }

    // The lost session's words are asked for while the next one listens.
    fn bridge_loss(&mut self, lost: &CallId, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if !self.open_bridge(at, desk) {
            return;
        }

        self.results.await_result(lost.clone());
        desk.read_result(lost);
        desk.save(SpokenSave::mark_alone(self.day, Some(self.mark())));
    }

    // The failed session gave its words with its last message, so they are saved with the mark of the next.
    fn bridge_failure(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if !self.open_bridge(at, desk) {
            return;
        }

        match self.writing() {
            Some(writing) => self.save(writing, false, desk),
            None => desk.save(SpokenSave::mark_alone(self.day, Some(self.mark()))),
        }
    }

    // False where the take has ended instead.
    fn open_bridge(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) -> bool {
        let may_bridge = self.bridges < Take::MOST_BRIDGES;
        if !may_bridge || !self.open_session(at, desk) {
            self.blame(EndCause::Bridge, None);
            self.finish(desk);
            return false;
        }

        self.bridges += 1;
        let ends_at = self.bridge.map(|bridge| bridge.ends_at);
        self.bridge = Some(Bridge {
            ends_at: ends_at.unwrap_or(at.plus_millis(Take::BRIDGE_WAIT)),
            retry_at: None,
            refusal: None,
        });
        if self.phase == TakePhase::Listening {
            self.phase = TakePhase::Bridging;
        }
        true
    }

    // Nobody is listened to from here on. What was captured before is still sent, but for a phone that was left: then nothing is.
    pub fn end(&mut self, at: EpochMillis, cause: EndCause, desk: &mut StepDesk<'_>) {
        if self.has_ended() {
            return;
        }
        if cause == EndCause::LeftFront && !self.has_started() {
            return self.come_to_nothing(cause, None, desk);
        }
        if cause == EndCause::LeftFront && self.bridge.is_some() {
            self.close_door(desk);
            self.lose_last();
            self.blame(cause, None);
            return self.finish(desk);
        }
        if self.phase == TakePhase::Ending {
            return;
        }

        let kept: Vec<Energy> = self.kept.frames.iter().map(|frame| frame.energy).collect();
        if self.phase == TakePhase::Connecting && !PauseRule::finds_speech(&kept) {
            return self.come_to_nothing(cause, None, desk);
        }

        self.blame(cause, None);
        self.close_microphone(desk);
        self.phase = TakePhase::Ending;
        if self.bridge.is_some() || !self.has_started() {
            self.kept.is_end_owed = true;
            return;
        }
        self.send_end(at, desk);
    }

    fn send_end(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        desk.send_end();
        self.end_sent_at = Some(at);
    }

    // Every word that is shown is saved as it came. The mark goes once all have answered, or stays for a recovery.
    fn finish(&mut self, desk: &mut StepDesk<'_>) {
        self.come_to_rest(desk);

        let is_all_answered = self.sessions.iter().all(Session::is_answered);
        match self.writing() {
            Some(writing) => self.save(writing, is_all_answered, desk),
            None => {
                let mark = (!is_all_answered).then(|| self.mark());
                desk.save(SpokenSave::mark_alone(self.day, mark));
            }
        }
        self.offer = Some(self.undo());
    }

    fn come_to_rest(&mut self, desk: &mut StepDesk<'_>) {
        self.close_microphone(desk);
        for session in &mut self.sessions {
            session.take_as_heard();
        }

        self.phase = TakePhase::Ended;
        self.bridge = None;
        self.kept = Kept::default();
        self.end_sent_at = None;
        self.results = AwaitedResults::default();
    }

    fn undo(&self) -> TakeUndo {
        TakeUndo {
            found: self.found.clone(),
            left: Words::new(self.written.document().body().to_owned()),
            calls: self.sessions.iter().map(|session| session.call().clone()).collect(),
        }
    }

    // The words of a session that was lost, or that nobody has them.
    pub fn hear_result(
        &mut self,
        call: &CallId,
        result: LiveResult,
        at: EpochMillis,
        desk: &mut StepDesk<'_>,
    ) {
        let words = match self.results.hear(call, result, at) {
            Some(ReadWords::Whole(words)) => Some(words),
            Some(ReadWords::AsHeard) => None,
            Some(ReadWords::AskedAgain) | None => return,
        };
        if let Some(session) = self.session(call) {
            session.give_up();
            session.take_as_heard();
        }

        if let Some(words) = words {
            self.place(call, words);
        }
        if let Some(writing) = self.writing() {
            self.save(writing, false, desk);
        }
    }

    // The day of its press is over, so it writes no page and waits for nothing. Its mark is cleared.
    pub fn leave_day(&mut self, desk: &mut StepDesk<'_>) {
        if self.has_ended() {
            return;
        }
        if !self.has_sessions() {
            return self.come_to_nothing(EndCause::DayEnd, None, desk);
        }

        self.blame(EndCause::DayEnd, None);
        if self.phase == TakePhase::Listening {
            desk.send_end();
        }
        self.close_door(desk);
        self.come_to_rest(desk);

        desk.save(SpokenSave::mark_alone(desk.held().page().day(), None));
        self.left = Words::new(desk.held().text().to_owned());
    }

    // Its words were taken off the page again.
    pub fn show_undone(&mut self, held: &HeldPage) {
        self.left = Words::new(held.text().to_owned());
    }

    // The store holds the page as it is given here, and not what the take saved in its last step.
    pub fn take_back(&mut self, stored: Option<TakeStored>, held: &HeldPage) {
        let is_restored = stored.is_some();
        if let Some(stored) = stored {
            for (session, part) in self.sessions.iter_mut().zip(stored.parts) {
                session.restore(part);
            }
            self.written = stored.written;
            self.has_written = stored.has_written;
        }

        // Until a save of its own has written the page, its words follow the page as it is.
        if !self.has_written {
            self.read_page(held);
        }
        if is_restored && self.has_ended() {
            self.offer = Some(self.undo());
        }
        self.left = Words::new(held.text().to_owned());
    }
}
