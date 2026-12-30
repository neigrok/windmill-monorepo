use std::sync::Arc;

use device_ai::ids::{CallId, PictureId};
use device_ai::service::{MediaType, Picture};
use device_ai::words::Words;
use device_coach::call::{AbilityCall, AbilityRefusal, AbilityResult};
use device_coach::end::{EndCode, EndState, TurnEnd};
use device_coach::picture::PictureRow;
use device_coach::product::{
    Abilities, DraftRow, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran,
    RoundMark, TurnRecords,
};
use device_kit::clock::Clock;
use product_roadmap::coach::{CoachMessage, MessageState};
use product_roadmap::ids::{MessageId, ThreadId, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::model::replica_meta::Binding;

use crate::coach::ability::{ReadAbility, RoadmapAbility, WriteAbility};
use crate::coach::input::CallInput;
use crate::coach::profile::RoadmapCoach;
use crate::coach::proposals::forget_replaced_words::ForgetReplacedWords;
use crate::coach::proposals::propose::ProposeRoadmapChange;
use crate::coach::readings::{AnswerRead, ReadListed, ReadTurn};
use crate::coach::records::chat_drafts::Chat;
use crate::coach::records::cut_write_short::CutWriteShort;
use crate::coach::records::end_turn::{EndTurn, EndedBy, RecordedEnd};
use crate::coach::records::facts::CallFacts;
use crate::coach::records::fail_turn::FailTurn;
use crate::coach::records::finish_write::FinishWrite;
use crate::coach::records::forget_chat_drafts::ForgetChatDrafts;
use crate::coach::records::forget_turn::ForgetTurn;
use crate::coach::records::keep_round::KeepRound;
use crate::coach::records::open_turn::{OpenTurn, OpenedRecords};
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::recover_turns::RecoverTurns;
use crate::coach::records::run_proposal::RunProposal;
use crate::coach::records::run_write::{AskedWrite, RunRefusal, RunWrite, StandingRun};
use crate::coach::records::running_mark::{CoachRun, RunMade, RunStage, RunningMark};
use crate::coach::records::show_text::ShowText;
use crate::coach::records::sweep_pictures::SweepPictures;
use crate::coach::records::withdraw_turn::WithdrawTurn;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing_reading::{Extent, StandingReading};
use crate::coach::turn_reads::TurnReads;
use crate::coach::turn_store::{TurnAct, TurnFault, TurnStore};
use crate::roadmaps::Roadmaps;

// Which turn it is: one about to ask what stands in a chat's draft, or the one that an earlier process left, which the phone marks.
#[derive(Clone)]
pub enum TurnSubject {
    Draft {
        chat: Chat,
        // None where the question begins a conversation.
        thread: Option<ThreadId>,
    },
    Left,
}

// What only the process that asked knows of its turn.
struct OpenedStage {
    records: OpenedRecords,
    chat: Chat,
    reads: TurnReads,
    calls: CallFacts,
}

enum TurnStage {
    Unopened(TurnSubject),
    Opened(Box<OpenedStage>),
    Recovered(MessageId),
}

// The answer as its record holds it, and when that was written.
#[derive(Default)]
struct ShownText {
    text: String,
    at: Option<u64>,
}

// One turn of Roadmap's Coach over the phone's store: its records, and what the model may do. It has no way to apply what Coach proposes, for that is the person's own act.
pub struct RoadmapTurn {
    store: TurnStore,
    coach: Arc<RoadmapCoach>,
    stage: TurnStage,
    shown: ShownText,
}

impl RoadmapTurn {
    // An answer is written to its record so often while it grows. The beginning of a round and the turn's end write all of it.
    const SHOWN_EVERY_MS: u64 = 1000;

    pub fn new(
        roadmaps: Arc<Roadmaps>,
        coach: Arc<RoadmapCoach>,
        clock: Box<dyn Clock>,
        binding: Option<Binding>,
        subject: TurnSubject,
    ) -> RoadmapTurn {
        RoadmapTurn {
            store: TurnStore::new(roadmaps, clock, binding),
            coach,
            stage: TurnStage::Unopened(subject),
            shown: ShownText::default(),
        }
    }

    // Coach's message, once there is one.
    pub fn message(&self) -> Option<&MessageId> {
        match &self.stage {
            TurnStage::Opened(opened) => Some(opened.records.ids().coach()),
            TurnStage::Recovered(message) => Some(message),
            TurnStage::Unopened(TurnSubject::Draft { .. } | TurnSubject::Left) => None,
        }
    }

    // The conversation of a question that this process sent, once it stands there.
    pub fn thread(&self) -> Option<&ThreadId> {
        match &self.stage {
            TurnStage::Opened(opened) => Some(opened.records.ids().thread()),
            TurnStage::Recovered(_)
            | TurnStage::Unopened(TurnSubject::Draft { .. } | TurnSubject::Left) => None,
        }
    }

    pub fn roadmaps(&self) -> &Roadmaps {
        self.store.roadmaps()
    }

    // Lets go of what only this phone kept of things that are gone: what was typed about a roadmap, the words that an Apply took the place of, and then the pictures that nothing names any more.
    pub fn sweep(&mut self) {
        let swept = [
            self.store.settle(ForgetChatDrafts),
            self.store.settle(ForgetReplacedWords),
            self.store.settle(SweepPictures).map(|_| ()),
        ];

        for fault in swept.into_iter().filter_map(Result::err) {
            self.store.report(fault);
        }
    }

    // Whether anything but the words of the answer was written since this was asked last.
    pub fn take_store_change(&mut self) -> bool {
        self.store.take_product_change()
    }

    pub fn text_writes(&self) -> u32 {
        self.store.changes().text_writes()
    }

    // What went wrong since this was asked last, for the app to report.
    pub fn take_faults(&mut self) -> Vec<TurnFault> {
        self.store.take_faults()
    }

    // The engine asks for nothing of a turn it did not open or recover first.
    fn running(&self) -> Result<MessageId, ProductFailure> {
        self.message().cloned().ok_or(ProductFailure::Fault)
    }

    // A write to the turn's own records. One that finds the turn over lets go of the phone's row of it.
    fn record<A, M>(&mut self, act: A) -> Result<M, ProductFailure>
    where
        A: TurnAct<Made = Result<M, RecordRefusal>> + Clone,
        M: Clone,
    {
        match self.store.settle(act) {
            Ok(Ok(made)) => Ok(made),
            Ok(Err(refusal)) => Err(self.refused(&refusal)),
            Err(fault) => Err(self.store.report(fault)),
        }
    }

    fn refused(&mut self, refusal: &RecordRefusal) -> ProductFailure {
        let failure = self.store.refused(refusal);
        if failure != ProductFailure::Gone {
            return failure;
        }

        match self.forget() {
            Ok(()) => failure,
            Err(failure) => failure,
        }
    }

    fn forget(&mut self) -> Result<(), ProductFailure> {
        let Some(message) = self.message().cloned() else {
            return Ok(());
        };

        let left = self.store.read(ReadTurn::new(message.clone()))?;
        self.finish_left(left.mark())?;
        let forgotten = self.store.settle(ForgetTurn::new(message));
        forgotten.map_err(|fault| self.store.report(fault))
    }

    fn keep_shown(&mut self, text: &Words) {
        self.shown = ShownText {
            text: text.as_str().to_owned(),
            at: Some(self.store.now()),
        };
    }

    // The subtasks that a write left for a commit of their own. Where the store never takes them, the turn's row says that they are missing.
    fn finish(&mut self, run: CoachRun) -> Result<CoachRun, ProductFailure> {
        match run.stage() {
            RunStage::Whole | RunStage::Short(_) => return Ok(run),
            RunStage::Rest(_) => {}
        }

        let message = self.running()?;
        let asked_in = run.asked_in().clone();
        let call = run.call().to_owned();
        let finish = FinishWrite::new(message.clone(), asked_in.clone(), call.clone());
        let fault = match self.store.settle(finish) {
            Ok(Ok(run)) => return Ok(run),
            Ok(Err(refusal)) => return Err(self.refused(&refusal)),
            Err(fault) => fault,
        };

        let code = fault.refusal_code();
        let failure = self.store.report(fault);
        let code = code.ok_or(failure)?;
        self.record(CutWriteShort::new(message, asked_in, call, code))
    }

    // What an earlier process, or a call that failed, left of the turn's writes. A store that cannot tell now what it holds of a roadmap is told of, and keeps no turn from its end.
    fn finish_left(&mut self, mark: Option<&RunningMark>) -> Result<(), ProductFailure> {
        for run in mark.map(RunningMark::runs).unwrap_or_default() {
            match self.finish(run.clone()) {
                Ok(_)
                | Err(
                    ProductFailure::Fault
                    | ProductFailure::RecordRefused
                    | ProductFailure::Refused(_),
                ) => {}
                Err(over @ (ProductFailure::Gone | ProductFailure::StaleSeat)) => return Err(over),
            }
        }

        Ok(())
    }

    fn read(
        &mut self,
        ability: ReadAbility,
        call: &AbilityCall,
    ) -> Result<AbilityResult, ProductFailure> {
        let TurnStage::Opened(opened) = &mut self.stage else {
            return Err(ProductFailure::Fault);
        };
        let input = call.input().json();
        let named = input.get("treeId").and_then(Json::as_str);
        let named = named.and_then(|named| TreeId::new(named).ok());

        let extent = match (ability, named) {
            (ReadAbility::ListTrees, _) | (_, None) => Extent::Whole,
            (_, Some(tree)) => Extent::Around(tree),
        };
        let reading = StandingReading::new(extent).with_stamps();
        let about = opened.records.about().tree();
        let read = self.store.answer(AnswerRead::new(ability, input.clone(), about, reading))?;

        let answer = match read.answer() {
            Ok(answer) => answer,
            Err(refusal) => {
                let code = refusal.code().name();
                opened.calls.push(CallFacts::call(ability.name(), input, code));
                return Ok(AbilityResult::Refused(AbilityRefusal::from(refusal)));
            }
        };
        if let Some(tree) = named {
            opened.reads.note_answer(read.standing(), tree, answer);
        }
        opened.calls.push_read(ability.name(), input, answer);
        let answer = Canonical::new(answer).as_str().to_owned();
        Ok(AbilityResult::Done(Words::new(answer)))
    }

    fn write(
        &mut self,
        ability: WriteAbility,
        call: &AbilityCall,
        asked_in: &CallId,
    ) -> Result<AbilityResult, ProductFailure> {
        let input = call.input().json();
        let named = input.get("treeId").and_then(Json::as_str);
        let Some(tree) = named.and_then(|named| TreeId::new(named).ok()) else {
            let refusal = CallInput::malformed();
            return Ok(self.refuse_write(ability.name(), input, &refusal));
        };

        let asked = AskedWrite::new(
            asked_in.clone(),
            call.id().to_owned(),
            ability,
            input.clone(),
        );
        let made = match self.make(tree, asked)? {
            Ok(made) => made,
            Err(refusal) => return Ok(self.refuse_write(ability.name(), input, &refusal)),
        };
        if let TurnStage::Opened(opened) = &mut self.stage {
            opened.calls.push(made.run().facts().clone());
        }
        let run = self.finish(made.run().clone())?;

        let standing = self.store.read(StandingReading::new(Extent::Around(tree)).with_stamps())?;
        let written = match run.made() {
            RunMade::Step { step, .. } => made.write().map(|write| (write, step)),
            RunMade::Proposal { .. } => None,
        };
        if let (TurnStage::Opened(opened), Some((write, step))) = (&mut self.stage, written) {
            opened.reads.note_write(&standing, write, step);
        }
        Ok(AbilityResult::Done(RoadmapTurn::told(ability, &run)))
    }

    // Changes that the model asks for and nobody but the person applies.
    fn propose(
        &mut self,
        call: &AbilityCall,
        asked_in: &CallId,
    ) -> Result<AbilityResult, ProductFailure> {
        let ability = ProposeRoadmapChange::NAME;
        let input = call.input().json();
        let named = input.get("treeId").and_then(Json::as_str);
        let Some(tree) = named.and_then(|named| TreeId::new(named).ok()) else {
            return Ok(self.refuse_write(ability, input, &CallInput::malformed()));
        };
        let TurnStage::Opened(opened) = &self.stage else {
            return Err(ProductFailure::Fault);
        };

        let message = opened.records.ids().coach().clone();
        let call = call.id().to_owned();
        let act = RunProposal::new(message, asked_in.clone(), call, tree, input.clone())
            .with_turn(opened.records.about().tree(), opened.reads.clone());
        let run = match self.made_once(act)? {
            Ok(run) => run,
            Err(refusal) => return Ok(self.refuse_write(ability, input, &refusal)),
        };

        if let TurnStage::Opened(opened) = &mut self.stage {
            opened.calls.push(run.facts().clone());
        }
        match run.made() {
            RunMade::Proposal { answer, .. } => {
                let answer = Canonical::new(answer).as_str().to_owned();
                Ok(AbilityResult::Done(Words::new(answer)))
            }
            RunMade::Step { .. } => Err(ProductFailure::Fault),
        }
    }

    // What a call made, or why it made nothing.
    fn made_once<A, M>(&mut self, act: A) -> Result<Result<M, CoachRefusal>, ProductFailure>
    where
        A: TurnAct<Made = Result<M, RunRefusal>> + Clone,
        M: Clone,
    {
        let fault = match self.store.settle(act) {
            Ok(Ok(made)) => return Ok(Ok(made)),
            Ok(Err(RunRefusal::Call(refusal))) => return Ok(Err(refusal)),
            Ok(Err(RunRefusal::Record(refusal))) => return Err(self.refused(&refusal)),
            Err(fault) => fault,
        };

        let code = fault.refusal_code();
        let failure = self.store.report(fault);
        code.map(CoachRefusal::new).map(Err).ok_or(failure)
    }

    // The write as it stands, or why it was not made.
    fn make(
        &mut self,
        tree: TreeId,
        asked: AskedWrite,
    ) -> Result<Result<StandingRun, CoachRefusal>, ProductFailure> {
        let TurnStage::Opened(opened) = &self.stage else {
            return Err(ProductFailure::Fault);
        };

        let act = RunWrite::new(
            opened.records.ids().coach().clone(),
            asked,
            opened.records.about().tree(),
            StandingReading::new(Extent::Around(tree)),
            opened.reads.clone(),
        );

        self.made_once(act)
    }

    fn refuse_write(
        &mut self,
        ability: &'static str,
        input: &Json,
        refusal: &CoachRefusal,
    ) -> AbilityResult {
        if let TurnStage::Opened(opened) = &mut self.stage {
            opened.calls.push(CallFacts::call(ability, input, refusal.code().name()));
        }

        AbilityResult::Refused(AbilityRefusal::from(refusal))
    }

    // What the model hears of a write that stands. Where a part of it does not, it hears which, and by what code.
    fn told(ability: WriteAbility, run: &CoachRun) -> Words {
        let told = match run.made() {
            RunMade::Proposal { answer, .. } => answer.clone(),
            RunMade::Step {
                step,
                stage: RunStage::Whole | RunStage::Rest(_),
                ..
            } => ability.result(step),
            RunMade::Step {
                receipt,
                stage: RunStage::Short(code),
                ..
            } => ObjectBuilder::new()
                .json("stands", receipt.fields())
                .json(
                    "missing",
                    Json::Array([Json::String("subtasks".into())].into()),
                )
                .str("code", code.name())
                .object(),
        };

        Words::new(Canonical::new(&told).as_str().to_owned())
    }

    // How the record says the turn ended.
    fn recorded_end(message: &CoachMessage) -> TurnEnd {
        let state = match message.state() {
            MessageState::Completed => EndState::Completed,
            MessageState::Declined => EndState::Declined,
            MessageState::Failed => EndState::Failed,
            MessageState::Stopped => EndState::Stopped,
            MessageState::Interrupted | MessageState::Running => EndState::Interrupted,
        };
        let text = Words::new(message.text().unwrap_or_default().to_owned());

        let code = message.refusal().map(|code| EndCode::Product(code.into()));
        TurnEnd::new(state, text, message.truncated(), code)
    }
}

impl TurnRecords for RoadmapTurn {
    // It is never made twice: where the store does not know whether it was, the question is in its draft or in a turn the phone marks, and the next start finds it there.
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        let TurnStage::Unopened(TurnSubject::Draft { chat, thread }) = &self.stage else {
            return Err(ProductFailure::Fault);
        };
        let chat = chat.clone();
        let records = match self.store.act(OpenTurn::new(chat.clone(), thread.clone())) {
            Ok(Ok(records)) => records,
            Ok(Err(refusal)) => return Err(self.store.refused(&refusal)),
            Err(fault) => return Err(self.store.report(fault)),
        };

        let asked = records.asked();
        let picture = asked.picture().and_then(|id| {
            let model = records.picture().and_then(PictureRow::from_row)?.into_model();
            Some(Picture::new(PictureId::new(id)?, MediaType::Jpeg, model))
        });
        if asked.picture().is_some() && picture.is_none() {
            self.store.report(TurnFault::MissingPicture);
        }
        let history = self.coach.history(records.earlier());
        let setting = self.coach.setting(records.setting());
        let opened = history.and_then(|history| {
            Ok(OpenedTurn::new(
                Question::new(
                    Words::new(asked.text().to_owned()),
                    picture.into_iter().collect(),
                ),
                Words::new(history),
                vec![Words::new(setting?)],
            ))
        });
        self.stage = TurnStage::Opened(Box::new(OpenedStage {
            records,
            chat,
            reads: TurnReads::default(),
            calls: CallFacts::default(),
        }));
        opened.map_err(|fault| self.store.report(TurnFault::Words(fault)))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        let left = match self.store.settle(RecoverTurns) {
            Ok(left) => left,
            Err(fault) => return Err(self.store.report(fault)),
        };

        // A phone asks one question at a time, so one of them at most still runs. The others are over, and are let go of.
        for turn in left {
            self.stage = TurnStage::Recovered(turn.mark().message().clone());
            let Some(text) = turn.text() else {
                self.forget()?;
                continue;
            };

            self.finish_left(Some(turn.mark()))?;
            let text = Words::new(text.to_owned());
            self.keep_shown(&text);
            return Ok(Some(MarkedTurn::new(text, turn.mark().round().cloned())));
        }
        Ok(None)
    }

    fn keep_round(&mut self, round: &RoundMark, text: &Words) -> Result<(), ProductFailure> {
        let message = self.running()?;
        let latest = match &self.stage {
            TurnStage::Opened(opened) => opened.calls.latest(),
            TurnStage::Unopened(_) | TurnStage::Recovered(_) => None,
        };
        let round = KeepRound::new(message, round.clone(), text.as_str().to_owned());
        self.record(round.with_latest(latest))?;

        self.keep_shown(text);
        Ok(())
    }

    fn show(&mut self, text: &Words) -> Result<(), ProductFailure> {
        let message = self.running()?;
        let now = self.store.now();
        let is_early =
            self.shown.at.is_some_and(|at| now.abs_diff(at) < RoadmapTurn::SHOWN_EVERY_MS);
        if is_early || self.shown.text == text.as_str() {
            return Ok(());
        }

        self.record(ShowText::new(message, text.as_str().to_owned()))?;
        self.keep_shown(text);
        Ok(())
    }

    // An end that its record refuses still ends the turn, by its state alone, and one that is refused even that is let go of. So no turn runs for ever.
    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        let message = self.running()?;
        let left = self.store.read(ReadTurn::new(message.clone()))?;
        self.finish_left(left.mark())?;

        let state = match end.state() {
            EndState::Completed => MessageState::Completed,
            EndState::Declined => MessageState::Declined,
            EndState::Failed => MessageState::Failed,
            EndState::Stopped => MessageState::Stopped,
            EndState::Interrupted => MessageState::Interrupted,
        };
        let calls = match &self.stage {
            TurnStage::Opened(opened) => Some(opened.calls.calls().to_vec()),
            TurnStage::Unopened(_) | TurnStage::Recovered(_) => None,
        };
        let code = end.code().map(|code| EndedBy::new(code.text())).transpose();
        let taken = match code {
            Ok(code) => {
                let recorded = RecordedEnd::new(state, end.text().as_str().to_owned())
                    .with_truncated(end.is_truncated())
                    .with_refusal(code)
                    .with_calls(calls);
                self.record(EndTurn::new(message.clone(), recorded))
            }
            Err(refusal) => Err(self.store.refused(&refusal)),
        };
        let is_failed = match taken {
            Ok(()) => false,
            Err(ProductFailure::RecordRefused) => true,
            Err(failure) => return Err(failure),
        };
        if is_failed && self.record(FailTurn::new(message.clone())).is_err() {
            self.forget()?;
            return Err(ProductFailure::Gone);
        }

        let held = self.store.read(ReadTurn::new(message))?;
        let held = held.message().map(RoadmapTurn::recorded_end).ok_or(ProductFailure::Gone)?;
        match is_failed {
            true => Ok(TurnEnd::new(
                held.state(),
                held.text().clone(),
                held.is_truncated(),
                Some(EndCode::HostFault),
            )),
            false if held.state() == end.state() => Ok(end.clone()),
            false => Ok(held),
        }
    }

    // Only the process that asked gives a question back. A turn with a write that stands did happen, and one whose withdrawal is refused stays: either ends failed, with its question in the conversation.
    fn withdraw(&mut self, _question: &Question) -> Result<DraftRow, ProductFailure> {
        let TurnStage::Opened(opened) = &self.stage else {
            return Err(ProductFailure::Fault);
        };

        let message = opened.records.ids().coach().clone();
        let row = DraftRow::new(&opened.chat.row_key());
        let withdrawal = WithdrawTurn::new(
            opened.records.ids().clone(),
            opened.chat.clone(),
            opened.records.asked().clone(),
        );
        let left = self.store.read(ReadTurn::new(message.clone()))?;
        self.finish_left(left.mark())?;
        let failure = match left.mark().is_some_and(|mark| !mark.runs().is_empty()) {
            true => ProductFailure::RecordRefused,
            false => match self.store.settle(withdrawal) {
                Ok(()) => return Ok(row),
                Err(fault) => self.store.report(fault),
            },
        };

        if failure == ProductFailure::RecordRefused {
            self.record(FailTurn::new(message))?;
        }
        Err(failure)
    }
}

impl Abilities for RoadmapTurn {
    fn check(
        &mut self,
        rule: ProductRule,
        call: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        let input = call.input().json();

        match rule {
            // Every ability is anybody's, signed in or not.
            ProductRule::Seat => Ok(None),
            ProductRule::Shape => {
                let refusal = self.coach.refusal(call.name(), input);
                Ok(refusal.as_ref().map(AbilityRefusal::from))
            }
            // A roadmap that is not on the person's list is the ability's to answer.
            ProductRule::Product => {
                let is_a_write = match RoadmapAbility::named(call.name()) {
                    Some(RoadmapAbility::Write(_) | RoadmapAbility::Propose) => true,
                    Some(RoadmapAbility::Read(_)) | None => false,
                };
                let named = input.get("treeId").and_then(Json::as_str);
                let named = named.and_then(|named| TreeId::new(named).ok()).filter(|_| is_a_write);
                let TurnStage::Opened(opened) = &self.stage else {
                    return Err(ProductFailure::Fault);
                };
                let about = opened.records.about().tree();
                let Some(elsewhere) = named.filter(|_| about.is_some() && named != about) else {
                    return Ok(None);
                };

                let refusal = CoachRefusal::naming(RefusalCode::OutOfScope, &elsewhere.text());
                let is_listed = self.store.read(ReadListed::new(elsewhere))?;
                Ok(is_listed.then_some(AbilityRefusal::from(&refusal)))
            }
        }
    }

    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure> {
        let answered = match RoadmapAbility::named(call.name()) {
            Some(RoadmapAbility::Read(read)) => self.read(read, call),
            Some(RoadmapAbility::Write(write)) => self.write(write, call, asked_in),
            Some(RoadmapAbility::Propose) => self.propose(call, asked_in),
            None => Err(ProductFailure::Fault),
        };

        answered.map(Ran::Answered)
    }
}
