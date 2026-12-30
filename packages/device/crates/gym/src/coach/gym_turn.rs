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
use device_coach::told::SeatKind;
use device_kit::service_call::CallFault;
use product_gym::addresses::AppOrigin;
use product_gym::coach::MessageState;
use product_gym::ids::{MessageId, ThreadId};
use sync_core::json::Json;

use crate::coach::ability::GymAbility;
use crate::coach::link_call::LinkCall;
use crate::coach::profile::GymCoach;
use crate::coach::readings::ReadTurn;
use crate::coach::records::act::CoachAct;
use crate::coach::records::chat::Chat;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::end_turn::EndTurn;
use crate::coach::records::fail_turn::FailTurn;
use crate::coach::records::forget_turn::ForgetTurn;
use crate::coach::records::keep_round::KeepRound;
use crate::coach::records::open_turn::{CarriedPicture, OpenTurn, OpenedRecords};
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::recover_turn::RecoverTurn;
use crate::coach::records::run_call::{AskedCall, RanCall, RunCall};
use crate::coach::records::show_text::ShowText;
use crate::coach::records::sweep_pictures::SweepPictures;
use crate::coach::records::withdraw_turn::WithdrawTurn;
use crate::coach::refusal::CoachRefusal;
use crate::coach::turn_store::{TurnFault, TurnStore};
use crate::gym::Gym;

// Which turn it is: one about to ask what stands in a chat's draft, or the one that an earlier process left, which the phone marks.
#[derive(Clone)]
pub enum TurnSubject {
    Draft(Chat),
    Left,
}

enum TurnStage {
    Unopened(TurnSubject),
    Opened(Box<OpenedRecords>),
    // Coach's message of the one that was left.
    Found(MessageId),
}

// One turn of Gym's Coach over the phone's store: its records, and what the model may do. It has no way to apply what Coach proposes, for that is the person's own act.
pub struct GymTurn {
    store: TurnStore,
    coach: Arc<GymCoach>,
    app: AppOrigin,
    seat: SeatKind,
    stage: TurnStage,
    // When its record last took the answer.
    shown_at: Option<u64>,
    // The call that waits for the service, and what is asked there.
    asks: Option<(AskedCall, LinkCall)>,
}

impl GymTurn {
    // An answer is written to its record so often while it grows. The beginning of a round and the turn's end write all of it.
    const SHOWN_EVERY_MS: u64 = 1000;

    pub fn new(
        store: TurnStore,
        coach: Arc<GymCoach>,
        app: AppOrigin,
        seat: SeatKind,
        subject: TurnSubject,
    ) -> GymTurn {
        GymTurn {
            store,
            coach,
            app,
            seat,
            stage: TurnStage::Unopened(subject),
            shown_at: None,
            asks: None,
        }
    }

    // Coach's message, once there is one.
    pub fn message(&self) -> Option<&MessageId> {
        match &self.stage {
            TurnStage::Opened(opened) => Some(opened.ids().answer()),
            TurnStage::Found(message) => Some(message),
            TurnStage::Unopened(TurnSubject::Draft(_) | TurnSubject::Left) => None,
        }
    }

    // The conversation of a question that this process sent, once it stands there.
    pub fn thread(&self) -> Option<&ThreadId> {
        match &self.stage {
            TurnStage::Opened(opened) => Some(opened.ids().thread()),
            TurnStage::Found(_)
            | TurnStage::Unopened(TurnSubject::Draft(_) | TurnSubject::Left) => None,
        }
    }

    pub fn gym(&self) -> &Gym {
        self.store.gym()
    }

    // Lets go of the pictures that nothing names any more.
    pub fn sweep_pictures(&mut self) {
        if let Err(fault) = self.store.settle(SweepPictures) {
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

    // What the service is asked for the call that waits for it.
    pub fn link_call(&self) -> Option<&LinkCall> {
        self.asks.as_ref().map(|(_, link)| link)
    }

    // Records that call with what the service answered it. A link that nobody heard of was not made, as far as the model is told.
    pub fn hear_link(&mut self, heard: Result<Json, CallFault>) -> Result<Ran, ProductFailure> {
        let (asked, _) = self.asks.take().ok_or(ProductFailure::Fault)?;

        self.settle_call(asked, Some(heard.map_err(|_| CoachRefusal::Refused)))
    }

    // Runs a call, or writes down what came of it already.
    fn settle_call(
        &mut self,
        asked: AskedCall,
        end: Option<Result<Json, CoachRefusal>>,
    ) -> Result<Ran, ProductFailure> {
        let message = self.running()?;
        let gym = Arc::clone(self.store.gym());
        let app = self.app.clone();
        let run = RunCall::new(message, asked.clone(), gym.seeds(), &app);
        let run = match end {
            Some(end) => run.settled(end),
            None => run,
        };

        let ran = match self.store.settle(run.clone()) {
            // What the store would not take is not made, and the call is told of as refused.
            Err(fault) if fault.is_of_the_write() => {
                self.store.report(fault);
                self.record(run.settled(Err(CoachRefusal::Refused)))?
            }
            Ok(Ok(ran)) => ran,
            Ok(Err(refusal)) => return Err(self.refused(&refusal)),
            Err(fault) => return Err(self.store.report(fault)),
        };
        Ok(match ran {
            RanCall::Answered(result) => Ran::Answered(AbilityResult::Done(result)),
            RanCall::Refused(outcome) => {
                let refusal = AbilityRefusal::new(outcome.name());
                Ran::Answered(AbilityResult::Refused(refusal))
            }
            RanCall::AsksService(link) => {
                self.asks = Some((asked, link));
                Ran::Elsewhere
            }
        })
    }

    // The engine asks for nothing of a turn it did not open or recover first.
    fn running(&self) -> Result<MessageId, ProductFailure> {
        self.message().cloned().ok_or(ProductFailure::Fault)
    }

    // A write to the turn's own records. One that finds the turn over lets go of the phone's mark of it.
    fn record<A, M>(&mut self, act: A) -> Result<M, ProductFailure>
    where
        A: CoachAct<Made = Result<M, RecordRefusal>> + Clone,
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

        let forgotten = self.store.settle(ForgetTurn::new(message));
        forgotten.map_err(|fault| self.store.report(fault))
    }

    // Whether the turn ended as it was to. An end that its record refuses still ends the turn, by its state alone, and one that is refused even that is let go of. So no turn runs for ever.
    fn finish(&mut self, message: &MessageId, end: EndTurn) -> Result<bool, ProductFailure> {
        match self.record(end) {
            Ok(()) => return Ok(true),
            Err(ProductFailure::RecordRefused) => {}
            Err(failure) => return Err(failure),
        }

        if self.record(FailTurn::new(message.clone())).is_err() {
            self.forget()?;
            return Err(ProductFailure::Gone);
        }
        Ok(false)
    }

    fn picture(carried: &CarriedPicture) -> Option<Picture> {
        let model = PictureRow::from_row(carried.row()?)?.into_model();

        Some(Picture::new(
            PictureId::new(carried.id())?,
            MediaType::Jpeg,
            model,
        ))
    }

    // How the record says the turn ended.
    fn recorded_end(answer: &CoachMessage, code: Option<EndCode>) -> TurnEnd {
        let state = match answer.message().state() {
            MessageState::Completed => EndState::Completed,
            MessageState::Declined => EndState::Declined,
            MessageState::Failed => EndState::Failed,
            MessageState::Stopped => EndState::Stopped,
            MessageState::Interrupted | MessageState::Running => EndState::Interrupted,
        };

        let text = Words::new(answer.message().text().to_owned());
        TurnEnd::new(state, text, answer.is_truncated(), code)
    }
}

impl TurnRecords for GymTurn {
    // It is never made twice: where the store does not know whether it was, the question is in its draft or in a turn the phone marks, and the next start finds it there.
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        let TurnStage::Unopened(TurnSubject::Draft(chat)) = &self.stage else {
            return Err(ProductFailure::Fault);
        };
        let records = match self.store.act(OpenTurn::new(chat.clone())) {
            Ok(Ok(records)) => records,
            Ok(Err(refusal)) => return Err(self.store.refused(&refusal)),
            Err(fault) => return Err(self.store.report(fault)),
        };

        // A picture of the question before may never have been on this phone. The question's own was.
        let own = records.pictures().first().filter(|_| records.asked().picture().is_some());
        if own.is_some_and(|own| GymTurn::picture(own).is_none()) {
            self.store.report(TurnFault::MissingPicture);
        }
        let pictures = records.pictures().iter().filter_map(GymTurn::picture);
        let question = Question::new(
            Words::new(records.asked().text().to_owned()),
            pictures.collect(),
        );

        let history = self.coach.history(records.earlier());
        let setting = records.open_workout().map(|open| self.coach.setting(open)).transpose();
        let opened = history.and_then(|history| {
            let context = setting?.into_iter().map(Words::new);
            Ok(OpenedTurn::new(
                question,
                Words::new(history),
                context.collect(),
            ))
        });
        self.stage = TurnStage::Opened(Box::new(records));
        opened.map_err(|fault| self.store.report(TurnFault::Words(fault)))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        let left = match self.store.settle(RecoverTurn) {
            Ok(left) => left,
            Err(fault) => return Err(self.store.report(fault)),
        };
        let Some(message) = left.mark().message() else {
            return Ok(None);
        };

        self.stage = TurnStage::Found(message.clone());
        let Some(text) = left.text() else {
            self.forget()?;
            return Ok(None);
        };

        let text = Words::new(text.to_owned());
        self.shown_at = Some(self.store.now());
        Ok(Some(MarkedTurn::new(text, left.mark().round().cloned())))
    }

    fn keep_round(&mut self, round: &RoundMark, text: &Words) -> Result<(), ProductFailure> {
        let message = self.running()?;
        self.record(KeepRound::new(message, round.call().clone(), text.as_str()))?;

        self.shown_at = Some(self.store.now());
        Ok(())
    }

    fn show(&mut self, text: &Words) -> Result<(), ProductFailure> {
        let message = self.running()?;
        let now = self.store.now();
        let is_early = self.shown_at.is_some_and(|at| now.abs_diff(at) < GymTurn::SHOWN_EVERY_MS);
        if is_early {
            return Ok(());
        }

        self.record(ShowText::new(message, text.as_str()))?;
        self.shown_at = Some(self.store.now());
        Ok(())
    }

    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        let message = self.running()?;
        let state = match end.state() {
            EndState::Completed => MessageState::Completed,
            EndState::Declined => MessageState::Declined,
            EndState::Failed => MessageState::Failed,
            EndState::Stopped => MessageState::Stopped,
            EndState::Interrupted => MessageState::Interrupted,
        };

        let ended = EndTurn::new(message.clone(), state);
        let ended = ended.with_answer(end.text().as_str(), end.is_truncated());
        let is_failed = !self.finish(&message, ended)?;

        let held = self.store.read(ReadTurn::new(message))?.ok_or(ProductFailure::Gone)?;
        let code = is_failed.then_some(EndCode::HostFault);
        let held = GymTurn::recorded_end(&held, code);
        match !is_failed && held.state() == end.state() {
            true => Ok(end.clone()),
            false => Ok(held),
        }
    }

    // Only the process that asked gives a question back. One whose withdrawal is refused stays, and ends failed with its question in the conversation.
    fn withdraw(&mut self, _question: &Question) -> Result<DraftRow, ProductFailure> {
        let TurnStage::Opened(opened) = &self.stage else {
            return Err(ProductFailure::Fault);
        };

        let message = opened.ids().answer().clone();
        let withdrawal = WithdrawTurn::new(opened.ids().clone(), opened.asked().clone());
        let failure = match self.record(withdrawal) {
            Ok(chat) => return Ok(DraftRow::new(&chat.row_key())),
            Err(failure) => failure,
        };

        if failure == ProductFailure::RecordRefused {
            let failed = EndTurn::new(message.clone(), MessageState::Failed);
            self.finish(&message, failed)?;
        }
        Err(failure)
    }
}

impl Abilities for GymTurn {
    fn check(
        &mut self,
        rule: ProductRule,
        call: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        let refused_by = match rule {
            ProductRule::Seat => Some(CoachRefusal::SeatRequired),
            ProductRule::Shape => Some(CoachRefusal::InvalidInput),
            // What a call may do to the gym is the ability's own to answer.
            ProductRule::Product => None,
        };

        let admitted = self.coach.admit(self.seat, call.name(), call.input().json());
        let refusal = admitted.err().filter(|refusal| Some(*refusal) == refused_by);
        Ok(refusal.map(AbilityRefusal::from))
    }

    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure> {
        let mut abilities = GymAbility::all().into_iter();
        let ability = abilities.find(|ability| ability.name() == call.name());
        let asked = AskedCall::new(
            asked_in.clone(),
            call.id().to_owned(),
            ability.ok_or(ProductFailure::Fault)?,
            call.input().json().clone(),
        );

        self.settle_call(asked, None)
    }
}
