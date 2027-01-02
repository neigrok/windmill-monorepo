use device_ai::ids::{CallId, CallIds};
use device_kit::day::EpochMillis;

use crate::talk::passage::ShownPage;
use crate::talk::recovery::TakeRecovery;
use crate::talk::spoken_save::{HeldPage, SpokenSave};
use crate::talk::step::{SentFrame, TakeOrder, TakeStep, TalkPhase};
use crate::talk::take::{TakeStored, TakeUndo};

// What a save changed in what Talk believes, as it was before. It comes back where the store did not take the save.
#[derive(Clone, Debug)]
pub enum Belief {
    // What a take thought the store to hold.
    Take(TakeStored),
    // The Undo that was spent, and the recovery it ended.
    Undo {
        offer: TakeUndo,
        ended: Option<TakeRecovery>,
    },
    // A recovery before it was told these words, and the page an Undo stood over then.
    Answer {
        call: CallId,
        before: TakeRecovery,
        offer: Option<TakeUndo>,
    },
}

// A step's saves, kept until the next one: the store may say that it did not take them.
#[derive(Clone, Debug, Default)]
pub struct SaveLedger {
    // What the phone holds after each save.
    leaves: Vec<HeldPage>,
    // Each with the place of its save.
    beliefs: Vec<(usize, Belief)>,
}

impl SaveLedger {
    // What stood before the saves that the store did not take, the latest first. It took each up to the last one that leaves what it holds now.
    pub fn taken_back(&self, held: &HeldPage) -> Vec<Belief> {
        let last_taken = self.leaves.iter().rposition(|left| left.holds_same(held));
        let taken = last_taken.map_or(0, |last| last + 1);

        let lost = self.beliefs.iter().rev().filter(|(save, _)| *save >= taken);
        lost.map(|(_, belief)| belief.clone()).collect()
    }
}

// What the parts of Talk share in one step: the page as the phone holds it, the names for new calls, and all that the step asks for.
pub struct StepDesk<'c> {
    held: HeldPage,
    calls: &'c mut dyn CallIds,
    microphone: Vec<TakeOrder>,
    closed: Vec<CallId>,
    opened: Vec<CallId>,
    read: Vec<CallId>,
    sent: Vec<SentFrame>,
    saves: Vec<SpokenSave>,
    ledger: SaveLedger,
}

impl<'c> StepDesk<'c> {
    pub fn new(held: HeldPage, calls: &'c mut dyn CallIds) -> StepDesk<'c> {
        StepDesk {
            held,
            calls,
            microphone: Vec::new(),
            closed: Vec::new(),
            opened: Vec::new(),
            read: Vec::new(),
            sent: Vec::new(),
            saves: Vec::new(),
            ledger: SaveLedger::default(),
        }
    }

    // The page as the saves of this step leave it.
    pub fn held(&self) -> &HeldPage {
        &self.held
    }

    pub fn mint(&mut self) -> Option<CallId> {
        self.calls.mint()
    }

    pub fn open_microphone(&mut self) {
        self.microphone.push(TakeOrder::OpenMicrophone);
    }

    pub fn close_microphone(&mut self) {
        self.microphone.push(TakeOrder::CloseMicrophone);
    }

    pub fn open_door(&mut self, call: &CallId) {
        self.opened.push(call.clone());
    }

    pub fn close_door(&mut self, call: &CallId) {
        if !self.closed.contains(call) {
            self.closed.push(call.clone());
        }
    }

    pub fn read_result(&mut self, call: &CallId) {
        if !self.read.contains(call) {
            self.read.push(call.clone());
        }
    }

    // One more captured frame, which joins the run before it. A take sends each frame it captured in its turn, so the run has no gap.
    pub fn send_audio(&mut self, frame: u64) {
        if let Some(SentFrame::Audio { last, .. }) = self.sent.last_mut() {
            *last = frame;
            return;
        }

        self.sent.push(SentFrame::Audio {
            first: frame,
            last: frame,
        });
    }

    pub fn send_commit(&mut self) {
        self.sent.push(SentFrame::Commit);
    }

    pub fn send_end(&mut self) {
        self.sent.push(SentFrame::End);
    }

    pub fn save(&mut self, save: SpokenSave) {
        self.held = self.held.after(&save);
        self.ledger.leaves.push(self.held.clone());
        self.saves.push(save);
    }

    // A save that comes back with a belief where the store does not take it.
    pub fn save_over(&mut self, save: SpokenSave, before: Belief) {
        self.ledger.beliefs.push((self.saves.len(), before));
        self.save(save);
    }

    // The orders by their kind, each once. A door that opens and closes in one step is not opened at all.
    pub fn into_step(
        self,
        phase: Option<TalkPhase>,
        page: Option<ShownPage>,
        wake_at: Option<EpochMillis>,
    ) -> (TakeStep, SaveLedger) {
        let is_both = |call: &CallId| self.opened.contains(call) && self.closed.contains(call);
        let closed = self.closed.iter().filter(|call| !is_both(call)).cloned();
        let opened = self.opened.iter().filter(|call| !is_both(call)).cloned();

        let mut orders = self.microphone;
        orders.extend(closed.map(TakeOrder::CloseDoor));
        orders.extend(opened.map(TakeOrder::OpenDoor));
        orders.extend(self.read.into_iter().map(TakeOrder::ReadResult));

        let step = TakeStep::new(phase, orders, self.sent, page, self.saves, wake_at);
        (step, self.ledger)
    }
}
