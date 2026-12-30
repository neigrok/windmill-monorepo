use device_ai::ids::CallId;
use device_journal::talk::mark::TakeMark;
use device_journal::talk::passage::Utf16Range;
use device_journal::talk::spoken_save::SpokenSave;
use device_journal::talk::step::{TakePhase, TakeStep, TalkPhase};
use product_journal::document::Document;
use sync_core::json::Json;

use crate::phone::StoryPhone;

// How the store stood after one save of a step.
struct Left {
    page: String,
    mark: Json,
    // The page it wrote, where it was the take's own or its recovery's.
    own: Option<String>,
    is_of_take: bool,
}

// Where a take's words stand, worked out from what the store was given and not from what the rules hold.
#[derive(Default)]
pub struct PassageWitness {
    // How long the text before the take is, once a door was opened for it.
    bytes_before: Option<usize>,
    calls: Vec<CallId>,
    // The page as the take or its recovery last left it, now and before the step.
    own: String,
    own_before: String,
    // Whether the take has written the page.
    has_written: bool,
    had_written: bool,
    read: Option<TakeMark>,
    left: Vec<Left>,
}

impl PassageWitness {
    fn holds_text(text: &str) -> &str {
        match Document::is_writing(text) {
            true => text,
            false => "",
        }
    }

    // The store took the saves of the step before up to the last that leaves it as it is now.
    pub fn see_unsaved(&mut self, phone: &StoryPhone) {
        let is_as_now = |left: &Left| left.page == phone.text() && left.mark == phone.mark;
        let taken = self.left.iter().rposition(is_as_now).map_or(0, |last| last + 1);
        let taken = &self.left[..taken];

        let own = taken.iter().rev().find_map(|left| left.own.clone());
        self.own = own.unwrap_or(self.own_before.clone());
        self.has_written =
            self.had_written || taken.iter().any(|left| left.is_of_take && left.own.is_some());
        if !self.has_written && self.bytes_before.is_some() {
            self.own = PassageWitness::holds_text(phone.text()).to_owned();
            self.bytes_before = Some(Document::without_trailing_whitespace(&self.own).len());
        }
    }

    pub fn begin_step(&mut self) {
        self.own_before = self.own.clone();
        self.had_written = self.has_written;
        self.left.clear();
    }

    // Only a recovery's write of the page and an Undo's have a guard.
    pub fn see_save(&mut self, save: &SpokenSave, phone: &StoryPhone) {
        let marked: Vec<CallId> = save.mark().map_or(vec![], PassageWitness::calls);
        let is_of_take = !save.is_guarded();
        if is_of_take {
            self.calls.extend(marked.iter().cloned());
        }

        let is_own = is_of_take
            || (save.mark().is_some() && marked.iter().all(|call| self.calls.contains(call)));
        let written = save.typed().map(|page| page.document().body().to_owned());
        let own = written.filter(|_| is_own);
        self.left.push(Left {
            page: phone.text().to_owned(),
            mark: phone.mark.clone(),
            own: own.clone(),
            is_of_take,
        });

        if let Some(own) = own {
            self.own = own;
            self.has_written = self.has_written || is_of_take;
        }
    }

    pub fn end_step(&mut self, phone: &StoryPhone) {
        self.read = TakeMark::from_row(&phone.mark).or(self.read.take());
    }

    // A take has just begun, or its first door was opened: it follows the page as this step's saves left it.
    pub fn see_begun(&mut self, has_door: bool, phone: &StoryPhone) {
        let mark = TakeMark::from_row(&phone.mark);

        self.bytes_before = mark.as_ref().filter(|_| has_door).map(|mark| mark.bytes_before());
        self.calls = mark.as_ref().map_or(vec![], PassageWitness::calls);
        self.own = PassageWitness::holds_text(phone.text()).to_owned();
        self.own_before = self.own.clone();
        self.has_written = false;
        self.had_written = false;
        for left in &mut self.left {
            left.own = None;
            left.is_of_take = false;
        }
    }

    fn calls(mark: &TakeMark) -> Vec<CallId> {
        mark.sessions().iter().map(|session| session.call().clone()).collect()
    }

    // Whether a step marks the take's words where they stand in the text it shows, and marks none where it shows none of the take's own.
    pub fn agrees_with(&self, step: &TakeStep, phone: &StoryPhone) -> bool {
        let shown = step.page().map(|page| (page.text().as_str(), page.passage()));
        let (text, passage) = shown.unwrap_or_default();

        let bytes_before = match step.phase() {
            None => None,
            Some(TalkPhase::Recovering | TalkPhase::Recovered) => {
                self.bytes_before_recovery(text, phone.takes.offers_undo())
            }
            Some(TalkPhase::Take(phase)) => {
                let is_stored = text == PassageWitness::holds_text(phone.text());
                let is_page = phase == TakePhase::Ended || is_stored;
                self.bytes_before.filter(|_| text == self.own || !is_page)
            }
        };
        passage == bytes_before.and_then(|bytes| PassageWitness::range_after(bytes, text))
    }

    fn bytes_before_recovery(&self, text: &str, offers_undo: bool) -> Option<usize> {
        let read = self.read.as_ref().filter(|_| text == self.own && offers_undo)?;
        let calls = PassageWitness::calls(read);
        let is_of_take = !calls.is_empty() && calls.iter().all(|call| self.calls.contains(call));

        is_of_take.then(|| read.bytes_before())
    }

    // After so many bytes and a blank line, to the end of the text.
    fn range_after(bytes_before: usize, text: &str) -> Option<Utf16Range> {
        let head = text.get(..bytes_before)?;
        let opening = match head {
            "" => String::new(),
            head => format!("{head}\n\n"),
        };
        text.strip_prefix(&opening).filter(|spoken| Document::is_writing(spoken))?;

        let units = |text: &str| text.encode_utf16().count();
        Some(Utf16Range::new(units(&opening), units(text)))
    }
}
