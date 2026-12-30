use device_ai::ids::CallId;
use device_ai::live::LiveResult;
use device_ai::words::Words;
use device_kit::day::EpochMillis;
use product_journal::document::Source;
use product_journal::page::Page;

use crate::talk::desk::StepDesk;
use crate::talk::mark::{PageDigest, TakeMark};
use crate::talk::passage::{Passage, ShownPage};
use crate::talk::spoken_save::{HeldPage, SpokenSave};
use crate::talk::step::{Deadline, DeadlineKind};

#[derive(Clone, Debug)]
struct AwaitedResult {
    call: CallId,
    // None while its answer is on its way.
    again_at: Option<EpochMillis>,
    was_gone: bool,
}

// What an answer says of a session's words.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadWords {
    Whole(Words),
    // Nobody has them, so what was heard stands.
    AsHeard,
    AskedAgain,
}

// The sessions whose words are asked for after they were cut off, in the order they were made.
#[derive(Clone, Debug, Default)]
pub struct AwaitedResults(Vec<AwaitedResult>);

impl AwaitedResults {
    const AGAIN_AFTER: i64 = 5_000;

    // Its answer is on its way.
    pub fn await_result(&mut self, call: CallId) {
        self.0.push(AwaitedResult {
            call,
            again_at: None,
            was_gone: false,
        });
    }

    pub fn awaits(&self, call: &CallId) -> bool {
        self.0.iter().any(|awaited| awaited.call == *call)
    }

    pub fn is_on_its_way(&self, call: &CallId) -> bool {
        self.0.iter().any(|awaited| awaited.call == *call && awaited.again_at.is_none())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    // None where nobody asked for them. Words that are gone are asked for once more, since the service may only just have closed the call.
    pub fn hear(
        &mut self,
        call: &CallId,
        result: LiveResult,
        at: EpochMillis,
    ) -> Option<ReadWords> {
        let awaited = self.0.iter_mut().find(|awaited| awaited.call == *call)?;

        let read = match result {
            LiveResult::Words(words) => ReadWords::Whole(words),
            LiveResult::Unknown => ReadWords::AsHeard,
            LiveResult::Gone if awaited.was_gone => ReadWords::AsHeard,
            LiveResult::Gone => {
                awaited.was_gone = true;
                ReadWords::AskedAgain
            }
            LiveResult::Open | LiveResult::Unread => ReadWords::AskedAgain,
        };
        match read {
            ReadWords::AskedAgain => self.ask_again(call, at),
            ReadWords::Whole(_) | ReadWords::AsHeard => self.give_up(call),
        }
        Some(read)
    }

    pub fn ask_again(&mut self, call: &CallId, now: EpochMillis) {
        let again_at = now.plus_millis(AwaitedResults::AGAIN_AFTER);

        for awaited in self.0.iter_mut().filter(|awaited| awaited.call == *call) {
            awaited.again_at = Some(again_at);
        }
    }

    pub fn give_up(&mut self, call: &CallId) {
        self.0.retain(|awaited| awaited.call != *call);
    }

    pub fn deadline(&self) -> Option<Deadline> {
        let again_at = self.0.iter().filter_map(|awaited| awaited.again_at).min()?;

        Some(Deadline::new(again_at, DeadlineKind::ResultAgain))
    }

    // Asks for the first whose time has come.
    pub fn read_due(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        let is_due = |awaited: &&mut AwaitedResult| awaited.again_at == Some(at);

        if let Some(awaited) = self.0.iter_mut().find(is_due) {
            awaited.again_at = None;
            desk.read_result(&awaited.call);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryCause {
    Recovered,
    // There was no mark, or one that stands on no page of today's.
    Dropped,
    // Another take began.
    Press,
    Undo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryEnd {
    cause: RecoveryCause,
    answered: usize,
}

impl RecoveryEnd {
    pub fn cause(self) -> RecoveryCause {
        self.cause
    }

    // The sessions whose words came.
    pub fn answered(self) -> usize {
        self.answered
    }
}

// The words of a take that nobody waits on any more: its app was ended, or it ended before all of its sessions had answered.
#[derive(Clone, Debug)]
pub struct TakeRecovery {
    mark: Option<TakeMark>,
    results: AwaitedResults,
    answered: usize,
    end: Option<RecoveryEnd>,
}

impl TakeRecovery {
    const GIVEN_UP_AFTER: i64 = 600_000;

    pub fn new(at: EpochMillis, desk: &mut StepDesk<'_>) -> TakeRecovery {
        TakeRecovery::begin(at, &AwaitedResults::default(), desk)
    }

    // By the mark the store holds after all. An answer that is on its way is not asked for twice.
    pub fn begun_again(&self, at: EpochMillis, desk: &mut StepDesk<'_>) -> TakeRecovery {
        TakeRecovery::begin(at, &self.results, desk)
    }

    fn begin(at: EpochMillis, asked: &AwaitedResults, desk: &mut StepDesk<'_>) -> TakeRecovery {
        let mark = desk.held().mark().cloned();
        let mut recovery = TakeRecovery {
            mark: mark.clone(),
            results: AwaitedResults::default(),
            answered: 0,
            end: None,
        };
        let Some(mark) = mark else {
            recovery.end(RecoveryCause::Dropped);
            return recovery;
        };

        let is_of_today = mark.is_on(desk.held().page().day());
        let is_misfit = TakeRecovery::misfits(&mark, desk.held().text());
        if !is_of_today || mark.sessions().is_empty() || is_misfit {
            recovery.drop_mark(desk);
            return recovery;
        }

        let sessions = mark.sessions().iter();
        let sessions =
            sessions.filter(|session| at < TakeRecovery::given_up_at(session.heard_at()));
        for session in sessions {
            recovery.results.await_result(session.call().clone());
            if !asked.is_on_its_way(session.call()) {
                desk.read_result(session.call());
            }
        }
        recovery.finish_when_read(desk);
        recovery
    }

    fn given_up_at(heard_at: EpochMillis) -> EpochMillis {
        heard_at.plus_millis(TakeRecovery::GIVEN_UP_AFTER)
    }

    // How many of its sessions' words have come.
    pub fn answered(&self) -> usize {
        self.answered
    }

    pub fn is_reading(&self) -> bool {
        self.end.is_none()
    }

    pub fn ended(&self) -> Option<RecoveryEnd> {
        self.end
    }

    pub fn deadline(&self) -> Option<Deadline> {
        let mark = self.mark.as_ref().filter(|_| self.is_reading())?;

        let awaited = mark.sessions().iter().filter(|session| self.results.awaits(session.call()));
        let given_up = awaited.map(|session| TakeRecovery::given_up_at(session.heard_at())).min();
        let given_up = given_up.map(|at| Deadline::new(at, DeadlineKind::GivenUp));
        [given_up, self.results.deadline()].into_iter().flatten().min()
    }

    // The page as it is held, and where it is lit the take's words on it.
    pub fn shown(&self, held: &HeldPage, is_lit: bool) -> ShownPage {
        let mark = self.mark.as_ref().filter(|_| is_lit);
        let passage = mark.and_then(|mark| Passage::read(held.text(), mark));
        let passage = passage.and_then(|passage| passage.range_in(held.text()));

        ShownPage::new(Words::new(held.text().to_owned()), passage)
    }

    // Whether all it reads is of these calls.
    pub fn is_of(&self, calls: &[CallId]) -> bool {
        let mark = self.mark.as_ref();

        mark.is_some_and(|mark| {
            mark.sessions().iter().all(|session| calls.contains(session.call()))
        })
    }

    // Whether it is by this mark that it reads.
    pub fn reads_by(&self, mark: &TakeMark) -> bool {
        self.mark.as_ref().is_some_and(|own| own.names_same(mark))
    }

    pub fn read_by(&mut self, mark: TakeMark) {
        self.mark = Some(mark);
    }

    pub fn ask_again(&mut self, call: &CallId, now: EpochMillis) {
        self.results.ask_again(call, now);
    }

    pub fn end(&mut self, cause: RecoveryCause) {
        self.results = AwaitedResults::default();
        self.end = Some(RecoveryEnd {
            cause,
            answered: self.answered,
        });
    }

    fn drop_mark(&mut self, desk: &mut StepDesk<'_>) {
        desk.save(SpokenSave::mark_alone(desk.held().page().day(), None));
        self.end(RecoveryCause::Dropped);
    }

    pub fn finish_when_read(&mut self, desk: &mut StepDesk<'_>) {
        if !self.is_reading() || !self.results.is_empty() {
            return;
        }

        desk.save(SpokenSave::mark_alone(desk.held().page().day(), None));
        self.end(RecoveryCause::Recovered);
    }

    // A mark of a day that is over is cleared before anything else, so an answer after midnight writes nothing.
    pub fn keep_to_day(&mut self, desk: &mut StepDesk<'_>) {
        let today = desk.held().page().day();
        let is_past = self.mark.as_ref().is_some_and(|mark| !mark.is_on(today));

        if self.is_reading() && is_past {
            self.drop_mark(desk);
        }
    }

    pub fn meet(&mut self, deadline: Deadline, desk: &mut StepDesk<'_>) {
        match deadline.kind() {
            DeadlineKind::ResultAgain => self.results.read_due(deadline.at(), desk),
            DeadlineKind::GivenUp => {
                let marked = self.mark.iter().flat_map(|mark| mark.sessions());
                let due = marked
                    .filter(|session| self.results.awaits(session.call()))
                    .find(|session| TakeRecovery::given_up_at(session.heard_at()) == deadline.at());
                if let Some(call) = due.map(|session| session.call().clone()) {
                    self.results.give_up(&call);
                }
                self.finish_when_read(desk);
            }
            DeadlineKind::DayEnd
            | DeadlineKind::LongestTake
            | DeadlineKind::OpenWait
            | DeadlineKind::BridgeWait
            | DeadlineKind::EndWait
            | DeadlineKind::BridgeRetry => {}
        }
    }

    // The save that puts a session's words in the place of what the page has of it, if they came and may be written.
    pub fn hear(
        &mut self,
        call: &CallId,
        result: LiveResult,
        at: EpochMillis,
        desk: &mut StepDesk<'_>,
    ) -> Option<SpokenSave> {
        let ReadWords::Whole(words) = self.results.hear(call, result, at)? else {
            return None;
        };
        self.answered += 1;

        let mark = self.mark.as_ref()?;
        if TakeRecovery::misfits(mark, desk.held().text()) {
            self.drop_mark(desk);
            return None;
        }

        let save = TakeRecovery::replacing(mark, call, &words, desk.held().page())?;
        self.mark = save.mark().cloned();
        Some(save)
    }

    // Whether the page is the very one the mark was saved with, and the mark's lengths are no take's all the same.
    fn misfits(mark: &TakeMark, text: &str) -> bool {
        PageDigest::new(text) == mark.page_digest() && Passage::read(text, mark).is_none()
    }

    // To be written only over the page the mark was saved with. None where that page is gone, has no room for the words, or would be left without one of the take's.
    fn replacing(mark: &TakeMark, call: &CallId, words: &Words, over: &Page) -> Option<SpokenSave> {
        let text = over.document().body();
        if PageDigest::new(text) != mark.page_digest() {
            return None;
        }

        let place = mark.sessions().iter().position(|session| session.call() == call)?;
        let passage = Passage::read(text, mark)?.with_part(place, words);
        let page = passage.page()?;

        let next_mark = mark.with_page(&page, &passage.saved_parts());
        let typed = over.with_body(page).ok()?.with_source(Source::Spoken);
        let save = SpokenSave::new(typed, over.clone(), Some(next_mark));
        Some(save.only_over(mark.page_digest()))
    }
}
