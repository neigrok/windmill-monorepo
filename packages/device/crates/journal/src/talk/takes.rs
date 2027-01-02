use device_ai::ids::{CallId, CallIds};
use device_ai::live::LiveResult;
use device_kit::day::EpochMillis;

use crate::talk::desk::{Belief, SaveLedger, StepDesk};
use crate::talk::passage::ShownPage;
use crate::talk::pause_rule::Energy;
use crate::talk::recovery::{RecoveryCause, TakeRecovery};
use crate::talk::spoken_save::HeldPage;
use crate::talk::step::{Deadline, StepMoment, TakeInput, TakeStep, TalkPhase};
use crate::talk::take::{EndCause, Opening, Take, TakeUndo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Take,
    Recovery,
}

// Talk in the journal's room: the take that a press began, the recovery of an earlier one, the Undo that an ended one leaves, and the one step that all of them take.
#[derive(Debug, Default)]
pub struct Takes {
    take: Option<Take>,
    recovery: Option<TakeRecovery>,
    // The part the room shows.
    shown: Option<Part>,
    offer: Option<TakeUndo>,
    // Of the step before, until the store has said whether it took its saves.
    ledger: SaveLedger,
}

impl Takes {
    pub fn take(&self) -> Option<&Take> {
        self.take.as_ref()
    }

    pub fn recovery(&self) -> Option<&TakeRecovery> {
        self.recovery.as_ref()
    }

    pub fn offers_undo(&self) -> bool {
        self.offer.as_ref().is_some_and(TakeUndo::is_offered)
    }

    // What the store did with the last step's saves comes first, then the day, then whatever is due by now, and the input last.
    pub fn step(
        &mut self,
        input: TakeInput,
        now: StepMoment,
        held: HeldPage,
        calls: &mut dyn CallIds,
    ) -> TakeStep {
        let mut desk = StepDesk::new(held, calls);
        if let Some(take) = &mut self.take {
            take.keep_offset(now.offset_seconds());
        }

        if matches!(input, TakeInput::Unsaved) {
            self.take_back(now.at(), &mut desk);
        }
        self.keep_to_day(&mut desk);
        self.meet_deadlines(now.at(), &mut desk);
        self.hand(input, now, &mut desk);
        self.settle();

        let phase = self.phase();
        let page = self.page(desk.held());
        let wake_at = self.deadline().map(|(_, deadline)| deadline.at());

        let (step, ledger) = desk.into_step(phase, page, wake_at);
        self.ledger = ledger;
        step
    }

    fn phase(&self) -> Option<TalkPhase> {
        match self.shown? {
            Part::Take => self.take.as_ref().map(|take| TalkPhase::Take(take.phase())),
            Part::Recovery => self.recovery.as_ref().map(|recovery| match recovery.is_reading() {
                true => TalkPhase::Recovering,
                false => TalkPhase::Recovered,
            }),
        }
    }

    fn page(&self, held: &HeldPage) -> Option<ShownPage> {
        match self.shown? {
            Part::Take => self.take.as_ref().map(|take| take.shown(held)),
            Part::Recovery => {
                let recovery = self.recovery.as_ref()?;
                // A recovery's page shows the words of a take that this room saw end.
                let is_lit = self.offer.as_ref().is_some_and(|offer| {
                    offer.is_offered() && offer.is_over(held) && recovery.is_of(offer.calls())
                });
                Some(recovery.shown(held, is_lit))
            }
        }
    }

    // The next that is due, and whose. Of two at one instant and of one kind the take's comes first: a quick one listens while a recovery still reads.
    fn deadline(&self) -> Option<(Part, Deadline)> {
        let take = self.take.as_ref().and_then(Take::deadline);
        let recovery = self.recovery.as_ref().and_then(TakeRecovery::deadline);

        match (take, recovery) {
            (Some(take), Some(recovery)) if recovery < take => Some((Part::Recovery, recovery)),
            (Some(take), Some(_) | None) => Some((Part::Take, take)),
            (None, recovery) => recovery.map(|recovery| (Part::Recovery, recovery)),
        }
    }

    fn meet_deadlines(&mut self, until: EpochMillis, desk: &mut StepDesk<'_>) {
        if let Some(recovery) = &mut self.recovery {
            recovery.keep_to_day(desk);
        }

        while let Some((part, deadline)) = self.deadline().filter(|(_, due)| due.at() <= until) {
            match (part, &mut self.take, &mut self.recovery) {
                (Part::Take, Some(take), _) => take.meet(deadline, desk),
                (Part::Recovery, _, Some(recovery)) => recovery.meet(deadline, desk),
                (Part::Take, None, _) | (Part::Recovery, _, None) => return,
            }
        }
        self.settle();
    }

    // An ended take hands over its Undo. One that ended before it had a session gives the room back to a recovery that still reads.
    fn settle(&mut self) {
        let Some(take) = &mut self.take else {
            return;
        };

        if let Some(offer) = take.take_offer() {
            self.offer = Some(offer);
        }

        let is_reading = self.recovery.as_ref().is_some_and(TakeRecovery::is_reading);
        if take.has_ended() && !take.has_sessions() && is_reading {
            self.shown = Some(Part::Recovery);
        }
    }

    // What the lost saves changed is as it was before them, the latest first. A recovery then reads by the mark that is stored.
    fn take_back(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        let mut stored = None;
        let mut has_returned = false;

        for belief in self.ledger.taken_back(desk.held()) {
            match belief {
                Belief::Take(before) => stored = Some(before),
                Belief::Undo { offer, ended } => {
                    self.offer = Some(offer);
                    has_returned = true;
                    self.recovery = ended.or(self.recovery.take());
                }
                Belief::Answer {
                    call,
                    mut before,
                    offer,
                } => {
                    before.ask_again(&call, at);
                    self.recovery = Some(before);
                    self.offer = offer;
                }
            }
        }

        if let Some(take) = &mut self.take {
            let stored = stored.filter(|stored| stored.is_of(take));
            take.take_back(stored, desk.held());
        }
        self.settle();

        // An Undo that comes back is one of this page alone.
        let is_over = self.offer.as_ref().is_some_and(|offer| offer.is_over(desk.held()));
        if has_returned && !is_over {
            self.offer = None;
        }

        let mark = desk.held().mark().cloned();
        let Some(reading) = self.recovery.as_mut().filter(|recovery| recovery.is_reading()) else {
            return;
        };
        match mark {
            Some(mark) if reading.reads_by(&mark) => reading.read_by(mark),
            Some(_) | None => *reading = reading.begun_again(at, desk),
        }
    }

    fn keep_to_day(&mut self, desk: &mut StepDesk<'_>) {
        let today = desk.held().page().day();

        self.offer = self.offer.take().filter(|offer| offer.found().day() == today);
        if let Some(take) = &mut self.take
            && take.day() != today
        {
            take.leave_day(desk);
        }
    }

    fn hand(&mut self, input: TakeInput, now: StepMoment, desk: &mut StepDesk<'_>) {
        let at = now.at();

        match input {
            TakeInput::Press => self.press(Opening::Slow, now, desk),
            TakeInput::Listen => self.press(Opening::Quick, now, desk),
            TakeInput::Checked { may_begin } => {
                if let Some(take) = self.take.as_mut().filter(|take| take.awaits_check()) {
                    take.hear_check(may_begin, at, desk);
                    self.give_way();
                }
            }
            TakeInput::Recover => self.recover(at, desk),
            TakeInput::Undo => self.undo(desk),
            TakeInput::Frames(energies) => self.capture(&energies, at, desk),
            TakeInput::Result { call, result } => self.hear_result(&call, result, at, desk),
            TakeInput::End => self.end(EndCause::Person, at, desk),
            TakeInput::LeftFront => self.end(EndCause::LeftFront, at, desk),
            TakeInput::MicrophoneTaken => self.end(EndCause::Microphone, at, desk),
            TakeInput::CaptureFailed => self.end(EndCause::Capture, at, desk),
            TakeInput::Heard { call, message } => {
                if let Some(take) = &mut self.take {
                    take.hear(&call, message, at, desk);
                }
            }
            TakeInput::Lost(call) => {
                if let Some(take) = &mut self.take {
                    take.hear_lost(&call, at, desk);
                }
            }
            TakeInput::Unopened { call, code } => {
                if let Some(take) = &mut self.take {
                    take.hear_unopened(&call, code, desk);
                }
            }
            TakeInput::Unreadable(call) => {
                if let Some(take) = &mut self.take {
                    take.hear_unreadable(&call, desk);
                }
            }
            TakeInput::Wake | TakeInput::Unsaved => {}
        }
    }

    // One that opens no door changes nothing else: an earlier take's Undo stays offered, and a recovery reads on.
    fn press(&mut self, opening: Opening, now: StepMoment, desk: &mut StepDesk<'_>) {
        if self.take.as_ref().is_some_and(|take| !take.has_ended()) {
            return;
        }

        let take = Take::new(now, opening, desk);
        let has_ended = take.has_ended();
        self.take = Some(take);
        if has_ended && self.shown == Some(Part::Recovery) {
            return;
        }

        self.shown = Some(Part::Take);
        self.give_way();
    }

    // To a take whose door opens.
    fn give_way(&mut self) {
        if !self.take.as_ref().is_some_and(Take::has_sessions) {
            return;
        }

        self.offer = None;
        if let Some(recovery) = self.recovery.as_mut().filter(|recovery| recovery.is_reading()) {
            recovery.end(RecoveryCause::Press);
        }
    }

    fn end(&mut self, cause: EndCause, at: EpochMillis, desk: &mut StepDesk<'_>) {
        if let Some(take) = &mut self.take {
            take.end(at, cause, desk);
        }
    }

    // Each frame is a step of its own, a tenth of a second after the one before it, so what is due between two of them comes between them.
    fn capture(&mut self, energies: &[Energy], from: EpochMillis, desk: &mut StepDesk<'_>) {
        let mut at = from;

        for energy in energies {
            self.meet_deadlines(at, desk);
            if let Some(take) = &mut self.take {
                take.capture(*energy, desk);
            }
            at = at.plus_millis(Take::FRAME);
        }
    }

    fn hear_result(
        &mut self,
        call: &CallId,
        result: LiveResult,
        at: EpochMillis,
        desk: &mut StepDesk<'_>,
    ) {
        let reading = self.recovery.as_mut().filter(|recovery| recovery.is_reading());
        let Some(recovery) = reading else {
            if let Some(take) = &mut self.take {
                take.hear_result(call, result, at, desk);
            }
            return;
        };

        let before = Belief::Answer {
            call: call.clone(),
            before: recovery.clone(),
            offer: self.offer.clone(),
        };
        let is_own = self.offer.as_ref().is_some_and(|offer| recovery.is_of(offer.calls()));
        if let Some(save) = recovery.hear(call, result, at, desk) {
            let offer = self.offer.as_mut().filter(|_| is_own);
            if let Some((offer, page)) = offer.zip(save.typed()) {
                offer.move_over(page);
            }
            desk.save_over(save, before);
        }
        recovery.finish_when_read(desk);
    }

    // None begins while a take runs or another one reads, and without a mark nothing is left to begin for.
    fn recover(&mut self, at: EpochMillis, desk: &mut StepDesk<'_>) {
        let is_running = self.take.as_ref().is_some_and(|take| !take.has_ended());
        let is_reading = self.recovery.as_ref().is_some_and(TakeRecovery::is_reading);
        let is_nothing_left = desk.held().mark().is_none() && self.shown.is_some();
        if is_running || is_reading || is_nothing_left {
            return;
        }

        self.recovery = Some(TakeRecovery::new(at, desk));
        self.shown = Some(Part::Recovery);
    }

    // Once, and only over the page as the take or its recovery left it.
    fn undo(&mut self, desk: &mut StepDesk<'_>) {
        let Some(offer) = self.offer.take_if(|offer| offer.is_offered()) else {
            return;
        };
        if !offer.is_over(desk.held()) {
            return;
        }

        let reading = self.recovery.as_mut().filter(|recovery| recovery.is_reading());
        let before = Belief::Undo {
            offer: offer.clone(),
            ended: reading.as_deref().cloned(),
        };
        desk.save_over(offer.save(desk.held()), before);
        if let Some(recovery) = reading {
            recovery.end(RecoveryCause::Undo);
        }
        if let Some(take) = &mut self.take {
            take.show_undone(desk.held());
        }
    }
}

#[cfg(test)]
mod tests {
    use device_ai::live::LiveMessage;
    use device_ai::words::Words;
    use product_journal::day::Day;
    use product_journal::page::{Page, WrittenPage};

    use super::*;

    struct CountedCallIds(u128);

    impl CallIds for CountedCallIds {
        fn mint(&mut self) -> Option<CallId> {
            self.0 += 1;
            Some(CallId::drawn(self.0))
        }
    }

    // A shared story of a page this long would be a file of megabytes.
    #[test]
    fn a_full_page_keeps_what_is_saved_and_takes_a_result_that_still_fits() {
        let long_page = "x".repeat(131_072 - 2 - 20);
        let written = WrittenPage {
            body: Some(long_page.clone()),
            ..WrittenPage::default()
        };
        let page = Page::new(Day::new("2026-10-01").unwrap(), written).unwrap();
        let mut held = HeldPage::new(page, None, false);
        let mut takes = Takes::default();
        let mut calls = CountedCallIds(0);

        let words = |text: &str| Words::new(text.to_owned());
        let heard = |call: u128, message: LiveMessage| TakeInput::Heard {
            call: CallId::drawn(call),
            message,
        };
        let turn = |call: u128, turn: u64, text: &str| {
            let words = words(text);
            heard(call, LiveMessage::Turn { turn, words })
        };
        let result = |call: u128, text: &str| TakeInput::Result {
            call: CallId::drawn(call),
            result: LiveResult::Words(words(text)),
        };
        let steps = [
            (0, TakeInput::Press),
            (1_000, heard(1, LiveMessage::Started)),
            (2_000, turn(1, 1, "Walked.")),
            (3_000, TakeInput::Lost(CallId::drawn(1))),
            (4_000, heard(2, LiveMessage::Started)),
            // All that the lost call heard has no room, so its turn stays.
            (5_000, result(1, "Walked to the river and back.")),
            (6_000, turn(2, 1, "Tea.")),
            (7_000, TakeInput::Lost(CallId::drawn(2))),
            (8_000, heard(3, LiveMessage::Started)),
            (9_000, turn(3, 1, "Out.")),
            // Nor has this turn, which ends the take.
            (10_000, turn(3, 2, "Home by dark.")),
            // Beside what is saved of the last call there are seven bytes for the one before it.
            (11_000, result(2, "Tea up.")),
            (25_000, TakeInput::Wake),
        ];

        let spoken = steps.map(|(after, input)| {
            let at = EpochMillis::new(1_790_856_000_000 + after);
            let step = takes.step(input, StepMoment::new(at, 0), held.clone(), &mut calls);
            held = step.saves().iter().fold(held.clone(), |held, save| held.after(save));
            held.text().strip_prefix(&long_page).unwrap().trim_start().to_owned()
        });
        assert_eq!(
            spoken,
            [
                "",
                "",
                "Walked.",
                "Walked.",
                "Walked.",
                "Walked.",
                "Walked. Tea.",
                "Walked. Tea.",
                "Walked. Tea.",
                "Walked. Tea. Out.",
                "Walked. Tea. Out.",
                "Walked. Tea up. Out.",
                "Walked. Tea up. Out.",
            ]
        );

        let ended = takes.take().and_then(Take::ended).unwrap();
        assert_eq!(ended.cause(), EndCause::PageFull);
        let sessions = held.mark().unwrap().sessions().iter();
        let bytes_saved: Vec<usize> = sessions.map(|session| session.bytes_saved()).collect();
        assert_eq!(bytes_saved, [7, 7, 4]);
    }
}
