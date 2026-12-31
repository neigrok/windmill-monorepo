use std::collections::VecDeque;
use std::mem;
use std::sync::Arc;

use device_ai::asking::{Admission, Asked, Asking, NoAnswer};
use device_ai::consent::{AiConsent, TurnedOn};
use device_ai::ids::{CallId, CallIds};
use device_ai::refusals::CallRefusal;
use device_ai::service::{AnswerEnd, Ask, ServiceHeard, Stop};
use device_ai::uploading::{Uploaded, Uploading};
use device_ai::words::{WordedJson, Words};
use sync_core::jcs::Canonical;
use sync_core::json::ObjectBuilder;

use crate::call::{AbilityCall, AbilityRefusal, AbilityResult};
use crate::conversation::Conversation;
use crate::end::{EndCode, EndState, TurnEnd, TurnOver};
use crate::gate::Gate;
use crate::product::{
    Abilities, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran, RoundMark,
    TurnRecords,
};
use crate::profile::Profile;
use crate::told::{Fault, SeatKind, Told, TurnTold};

// Whether the phone says that it has a connection, as it stands now.
pub trait Connection {
    fn is_connected(&self) -> bool;
}

// What a turn asks of the phone it runs on.
pub struct TurnPorts {
    consent: Arc<dyn AiConsent + Send + Sync>,
    connection: Arc<dyn Connection + Send + Sync>,
    calls: Box<dyn CallIds + Send>,
    // An answer is written to its record so often while it grows. The beginning of a round and the turn's end write all of it.
    shown_every_ms: u64,
}

impl TurnPorts {
    pub fn new(
        consent: Arc<dyn AiConsent + Send + Sync>,
        connection: Arc<dyn Connection + Send + Sync>,
        calls: Box<dyn CallIds + Send>,
        shown_every_ms: u64,
    ) -> TurnPorts {
        TurnPorts {
            consent,
            connection,
            calls,
            shown_every_ms,
        }
    }
}

// What happened, for the turn to take in.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    // Of the ask that had this number. What an earlier one still says is not listened to.
    Service { number: u64, heard: ServiceHeard },
    // What came of an ability that runs elsewhere.
    Ability(Result<Ran, ProductFailure>),
    Clock,
    Stop,
    SeatChanges,
}

// The one thing to do now.
#[derive(Debug, PartialEq)]
pub enum Next<'a> {
    // `step` is to be called with the product. An ask under way goes on.
    Step(Step),
    // Asked once for each number, which it keeps for as long as it is to be listened to. An ask with an older number is dropped. The clock is told at `until`.
    Ask {
        number: u64,
        ask: Ask<'a>,
        until: Option<u64>,
    },
    // Nothing is under way, and the clock is told at `until`.
    Wait {
        until: u64,
    },
    // An ability runs elsewhere, and its result is to be heard.
    Elsewhere,
    Over(&'a TurnOver),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Open,
    Recover,
    KeepRound,
    Show,
    Check(ProductRule),
    Run,
    End,
    Withdraw,
}

#[derive(Debug)]
enum Phase {
    Opening,
    Recovering,
    Uploading(Uploading),
    KeepingRound(RoundMark),
    Asking(Asking),
    Calling(Calling),
    Ending(Ending),
    Over(TurnOver),
}

// The abilities that one answer asked for, taken one after another.
#[derive(Debug)]
struct Calling {
    asked_in: CallId,
    answer: WordedJson,
    left: VecDeque<AbilityCall>,
    stage: Stage,
    results: Vec<WordedJson>,
}

// What the first call that is left waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    New,
    Rule(ProductRule),
    Run,
    Elsewhere,
}

#[derive(Debug)]
struct Ending {
    state: EndState,
    is_truncated: bool,
    code: Option<EndCode>,
    is_withdrawn: bool,
}

impl Ending {
    fn new(state: EndState) -> Ending {
        Ending {
            state,
            is_truncated: false,
            code: None,
            is_withdrawn: false,
        }
    }

    fn failed(code: EndCode) -> Ending {
        Ending {
            code: Some(code),
            ..Ending::new(EndState::Failed)
        }
    }

    // Withdrawn where it is certain that the service took nothing of the turn.
    fn withdrawn_if(self, is_withdrawn: bool) -> Ending {
        Ending {
            is_withdrawn,
            ..self
        }
    }
}

// One question and all that comes of it, without any reading, writing or waiting of its own. It hears what happened, says the one next thing to do, and each `step` is one call of the product. Between any two of them Stop, another person's sign-in or a lost connection may be heard.
pub struct Turn {
    profile: Arc<Profile>,
    ports: TurnPorts,
    seat: SeatKind,
    started_at: u64,
    phase: Phase,
    // Both from the moment the turn is on its record. A recovered one has neither.
    opened: Option<(Question, Conversation)>,
    is_on_record: bool,
    text: Words,
    // Whether the record does not hold all of the text yet.
    has_new_text: bool,
    // When the record last took the text.
    shown_at: u64,
    // The text before a recovered round, until its answer begins to come again.
    recovered_before: Option<Words>,
    is_recovered: bool,
    is_stop_asked: bool,
    gate: Gate,
    rounds: u64,
    is_round_counted: bool,
    refusals: u64,
    asks: u64,
    told: Vec<Told>,
}

impl Turn {
    // Nothing is kept of it before its first step, so a question whose turn never took one is still in its draft.
    pub fn new(profile: Arc<Profile>, seat: SeatKind, ports: TurnPorts, now: u64) -> Turn {
        Turn {
            gate: Gate::new(&profile),
            profile,
            ports,
            seat,
            started_at: now,
            phase: Phase::Opening,
            opened: None,
            is_on_record: false,
            text: Words::default(),
            has_new_text: false,
            shown_at: now,
            recovered_before: None,
            is_recovered: false,
            is_stop_asked: false,
            rounds: 0,
            is_round_counted: false,
            refusals: 0,
            asks: 0,
            told: Vec::new(),
        }
    }

    // A turn that an earlier process left running. It reads one answer at most and then ends.
    pub fn recovered(profile: Arc<Profile>, seat: SeatKind, ports: TurnPorts, now: u64) -> Turn {
        Turn {
            phase: Phase::Recovering,
            is_recovered: true,
            ..Turn::new(profile, seat, ports, now)
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    // How it ended, or none while it runs.
    pub fn over(&self) -> Option<&TurnOver> {
        match &self.phase {
            Phase::Over(over) => Some(over),
            Phase::Opening
            | Phase::Recovering
            | Phase::Uploading(_)
            | Phase::KeepingRound(_)
            | Phase::Asking(_)
            | Phase::Calling(_)
            | Phase::Ending(_) => None,
        }
    }

    // Whether what the ask of this number brings is still heard.
    pub fn listens_to(&self, number: u64) -> bool {
        let is_asking = matches!(self.phase, Phase::Uploading(_) | Phase::Asking(_));
        is_asking && number == self.asks
    }

    // When the words that the record does not hold yet are to be written to it. None where it holds them all, and once the end is to write them.
    pub fn shows_at(&self) -> Option<u64> {
        let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));

        (is_growing && self.has_new_text).then_some(self.shown_at + self.ports.shown_every_ms)
    }

    // Whether the next step writes them.
    pub fn has_text_to_show(&self, now: u64) -> bool {
        self.shows_at().is_some_and(|at| at <= now)
    }

    // Whether an ability runs elsewhere, and what came of it is not heard yet.
    pub fn waits_for_ability(&self) -> bool {
        matches!(&self.phase, Phase::Calling(calling) if calling.stage == Stage::Elsewhere)
    }

    // Whether an answer that broke off is asked for again.
    pub fn is_reconnecting(&self) -> bool {
        matches!(&self.phase, Phase::Asking(asking) if asking.is_reconnecting())
    }

    // The answer so far.
    pub fn text(&self) -> &Words {
        &self.text
    }

    // Everything there is to tell since it was last asked for.
    pub fn take_told(&mut self) -> Vec<Told> {
        mem::take(&mut self.told)
    }

    pub fn next(&mut self, now: u64) -> Next<'_> {
        self.let_leave(now);
        if matches!(self.phase, Phase::Asking(_)) && !self.is_round_counted {
            self.is_round_counted = true;
            self.rounds += u64::from(!self.is_recovered);
        }

        let number = self.asks;
        match &self.phase {
            Phase::Opening => Next::Step(Step::Open),
            Phase::Recovering => Next::Step(Step::Recover),
            Phase::KeepingRound(_) => Next::Step(Step::KeepRound),
            Phase::Asking(_) | Phase::Calling(_) if self.has_text_to_show(now) => {
                Next::Step(Step::Show)
            }
            Phase::Uploading(uploading) => match uploading.ask() {
                Some(ask) => Next::Ask {
                    number,
                    ask,
                    until: None,
                },
                None => Next::Wait { until: now },
            },
            Phase::Asking(asking) => {
                let until = asking.until();
                match asking.ask() {
                    Some(ask) => Next::Ask {
                        number,
                        ask,
                        until: Some(until),
                    },
                    None => Next::Wait { until },
                }
            }
            Phase::Calling(calling) => match calling.stage {
                Stage::New => Next::Step(Step::Check(ProductRule::Seat)),
                Stage::Rule(rule) => Next::Step(Step::Check(rule)),
                Stage::Run => Next::Step(Step::Run),
                Stage::Elsewhere => Next::Elsewhere,
            },
            Phase::Ending(ending) if ending.is_withdrawn => Next::Step(Step::Withdraw),
            Phase::Ending(_) => Next::Step(Step::End),
            Phase::Over(over) => Next::Over(over),
        }
    }

    pub fn hear(&mut self, heard: Heard, now: u64) {
        match heard {
            Heard::Service { number, heard } => {
                if number == self.asks {
                    self.service_answered(heard, now);
                }
            }
            Heard::Ability(ran) => match ran {
                _ if !self.waits_for_ability() => {}
                Ok(Ran::Answered(result)) => self.answer_call(&result),
                Ok(Ran::Elsewhere) => {}
                Err(failure) => self.product_failed(failure, now),
            },
            Heard::Clock => {
                if let Phase::Asking(asking) = &mut self.phase {
                    let asked = asking.wake(now);
                    self.asked(asked, now);
                }
            }
            Heard::Stop => self.is_stop_asked = true,
            Heard::SeatChanges => match self.phase {
                Phase::Ending(_) | Phase::Over(_) => {}
                Phase::Opening
                | Phase::Recovering
                | Phase::Uploading(_)
                | Phase::KeepingRound(_)
                | Phase::Asking(_)
                | Phase::Calling(_) => self.end(Ending::new(EndState::Interrupted), now),
            },
        }

        self.settle(now);
    }

    // The one product call that `next` named.
    pub fn step<P: TurnRecords + Abilities + ?Sized>(&mut self, product: &mut P, now: u64) {
        let has_text_to_show = self.has_text_to_show(now);
        // A product that panics leaves the turn at this end, so nothing it was asked for is asked twice.
        let unlucky = Phase::Ending(self.failed_or_interrupted(EndCode::HostFault));

        match mem::replace(&mut self.phase, unlucky) {
            Phase::Opening => match product.open() {
                Ok(opened) => self.opened(opened, now),
                Err(failure) => self.product_failed(failure, now),
            },
            Phase::Recovering => match product.recover() {
                Ok(Some(marked)) => self.found(marked, now),
                Ok(None) => self.phase = Phase::Over(TurnOver::Gone),
                Err(failure) => self.product_failed(failure, now),
            },
            Phase::KeepingRound(mark) => match product.keep_round(&mark, &self.text) {
                Ok(()) => self.ask_for_round(mark, now),
                Err(failure) => self.product_failed(failure, now),
            },
            phase @ (Phase::Asking(_) | Phase::Calling(_)) if has_text_to_show => {
                match product.show(&self.text) {
                    Ok(()) => {
                        self.has_new_text = false;
                        self.shown_at = now;
                        self.phase = phase;
                    }
                    Err(failure) => self.product_failed(failure, now),
                }
            }
            Phase::Calling(calling) => self.step_call(calling, product, now),
            Phase::Ending(ending) => self.write_end(ending, product, now),
            phase @ (Phase::Uploading(_) | Phase::Asking(_) | Phase::Over(_)) => self.phase = phase,
        }

        self.settle(now);
    }

    fn step_call<P: TurnRecords + Abilities + ?Sized>(
        &mut self,
        mut calling: Calling,
        product: &mut P,
        now: u64,
    ) {
        let Some(call) = calling.left.front() else {
            self.phase = Phase::Calling(calling);
            return;
        };
        let profile = Arc::clone(&self.profile);
        let tool = profile.tool(call.name());

        match (calling.stage, tool) {
            (Stage::Rule(rule), Some(tool)) => match product.check(rule, call) {
                Ok(refused) => {
                    let of_the_turn = match rule {
                        ProductRule::Shape => self.gate.refusal(&profile, tool),
                        ProductRule::Seat | ProductRule::Product => None,
                    };
                    calling.stage = match rule {
                        ProductRule::Seat => Stage::Rule(ProductRule::Shape),
                        ProductRule::Shape => Stage::Rule(ProductRule::Product),
                        ProductRule::Product => Stage::Run,
                    };
                    self.phase = Phase::Calling(calling);
                    if let Some(refusal) = refused.or(of_the_turn.map(AbilityRefusal::new)) {
                        self.refuse_call(refusal);
                    }
                }
                Err(failure) => self.product_failed(failure, now),
            },
            (Stage::Run, Some(tool)) => {
                self.gate.count_run(tool);
                match product.run(call, &calling.asked_in) {
                    Ok(Ran::Answered(result)) => {
                        self.phase = Phase::Calling(calling);
                        self.answer_call(&result);
                    }
                    Ok(Ran::Elsewhere) => {
                        calling.stage = Stage::Elsewhere;
                        self.phase = Phase::Calling(calling);
                    }
                    Err(failure) => self.product_failed(failure, now),
                }
            }
            (Stage::New | Stage::Elsewhere, _) | (Stage::Rule(_) | Stage::Run, None) => {
                self.phase = Phase::Calling(calling);
            }
        }
    }

    fn write_end<P: TurnRecords + ?Sized>(&mut self, ending: Ending, product: &mut P, now: u64) {
        let end = TurnEnd::new(
            ending.state,
            self.text.clone(),
            ending.is_truncated,
            ending.code,
        );
        self.phase = Phase::Over(TurnOver::Unrecorded(end.clone()));

        let written = match &self.opened {
            Some((question, _)) if ending.is_withdrawn => {
                product.withdraw(question).map(|question| TurnOver::Withdrawn {
                    why: end.clone(),
                    question,
                })
            }
            Some(_) | None => product.end(&end).map(TurnOver::Recorded),
        };
        match written {
            Ok(over) => self.finish(over, &end, now),
            Err(ProductFailure::Gone | ProductFailure::StaleSeat) => {
                self.finish(TurnOver::Gone, &end, now);
            }
            Err(failure) => {
                if failure == ProductFailure::Fault {
                    self.told.push(Told::Fault(Fault::Product));
                }
                self.finish(TurnOver::Unrecorded(end.clone()), &end, now);
            }
        }
    }

    fn opened(&mut self, opened: OpenedTurn, now: u64) {
        let conversation = Conversation::new(&self.profile, &opened);
        let question = opened.into_question();
        let has_pictures = !question.pictures().is_empty();
        let uploading = Uploading::new(question.pictures());
        self.opened = Some((question, conversation));
        self.is_on_record = true;

        let may_send = self.ports.connection.is_connected() && self.ports.consent.is_turned_on();
        if !may_send {
            self.end(Ending::new(EndState::Interrupted).withdrawn_if(true), now);
            return;
        }
        if !has_pictures {
            self.start_round(now);
            return;
        }
        self.asks += 1;
        self.phase = Phase::Uploading(uploading);
    }

    fn found(&mut self, marked: MarkedTurn, now: u64) {
        let (text, round) = marked.into_parts();
        self.text = text;
        self.is_on_record = true;

        // The process ended before a first round, so there is nothing to read.
        let Some(round) = round else {
            self.end(Ending::new(EndState::Interrupted), now);
            return;
        };
        let Some(before) = self.text.beginning(round.bytes_before()) else {
            self.told.push(Told::Fault(Fault::Product));
            self.end(Ending::new(EndState::Interrupted), now);
            return;
        };

        self.recovered_before = Some(before);
        self.shown_at = now;
        self.asks += 1;
        self.phase = Phase::Asking(Asking::reading(round.call().clone(), now));
    }

    fn start_round(&mut self, now: u64) {
        if self.is_stop_asked {
            self.end(Ending::new(EndState::Stopped), now);
            return;
        }
        if self.rounds >= self.profile.limits().model_calls() {
            self.end(Ending::failed(EndCode::ModelCallLimit), now);
            return;
        }
        if !self.ports.consent.is_turned_on() {
            let ending = Ending::new(EndState::Interrupted).withdrawn_if(self.rounds == 0);
            self.end(ending, now);
            return;
        }

        let Some(call) = self.ports.calls.mint() else {
            self.product_failed(ProductFailure::Fault, now);
            return;
        };
        let bytes_before = self.text.as_str().len();
        self.phase = Phase::KeepingRound(RoundMark::new(call, bytes_before));
    }

    fn ask_for_round(&mut self, mark: RoundMark, now: u64) {
        let Some((question, conversation)) = &self.opened else {
            return;
        };
        let body = conversation.request(&self.profile);
        let asking = Asking::new(mark.call().clone(), body, question.pictures(), now);

        self.has_new_text = false;
        self.shown_at = now;
        self.is_round_counted = false;
        self.asks += 1;
        self.phase = Phase::Asking(asking);
    }

    // Whatever carries a person's words waits here until they are asked once more whether Coach is on, and whether they pressed Stop.
    fn let_leave(&mut self, now: u64) {
        let is_leaving = match &self.phase {
            Phase::Uploading(uploading) => uploading.is_about_to_leave(),
            Phase::Asking(asking) => asking.is_about_to_leave(),
            Phase::Opening
            | Phase::Recovering
            | Phase::KeepingRound(_)
            | Phase::Calling(_)
            | Phase::Ending(_)
            | Phase::Over(_) => false,
        };
        if !is_leaving {
            return;
        }
        if self.is_stop_asked {
            self.end(Ending::new(EndState::Stopped), now);
            return;
        }

        let turned_on = TurnedOn::asked(&*self.ports.consent);
        self.asks += 1;
        let has_an_errand = match (&mut self.phase, turned_on) {
            (Phase::Uploading(uploading), Some(turned_on)) => {
                uploading.leave(turned_on);
                true
            }
            (Phase::Asking(asking), Some(turned_on)) => {
                asking.leave(turned_on, now);
                true
            }
            // The service may have an answer for what was sent before, and reading it sends nothing.
            (Phase::Asking(asking), None) => asking.read_only(),
            _ => false,
        };
        if !has_an_errand {
            let ending = Ending::new(EndState::Interrupted).withdrawn_if(self.rounds <= 1);
            self.end(ending, now);
        }
    }

    fn service_answered(&mut self, heard: ServiceHeard, now: u64) {
        if let ServiceHeard::PassRefused(refusal) = &heard
            && refusal.is_defect()
        {
            self.told.push(Told::Fault(Fault::Pass));
        }

        match &mut self.phase {
            Phase::Uploading(uploading) => match uploading.hear(heard) {
                Uploaded::Listening | Uploaded::Leaving => {}
                Uploaded::Anew => self.asks += 1,
                Uploaded::AllKept => self.start_round(now),
                Uploaded::GaveUp(why) => self.gave_up(why, now),
            },
            Phase::Asking(asking) => {
                let asked = asking.hear(heard, now);
                self.asked(asked, now);
            }
            Phase::Opening
            | Phase::Recovering
            | Phase::KeepingRound(_)
            | Phase::Calling(_)
            | Phase::Ending(_)
            | Phase::Over(_) => {}
        }
    }

    fn asked(&mut self, asked: Asked, now: u64) {
        match asked {
            Asked::Listening | Asked::Leaving => {}
            Asked::Anew => self.asks += 1,
            Asked::Text(words) => {
                if let Some(before) = self.recovered_before.take() {
                    self.text = before;
                }
                self.text.push(&words);
                self.has_new_text = true;
            }
            Asked::Ended(end) => self.round_ended(end, now),
            Asked::Failed(failure) => {
                if failure.is_defect() {
                    self.told.push(Told::Fault(Fault::Call));
                }
                self.end(Ending::failed(EndCode::Answer(failure)), now);
            }
            Asked::GaveUp(why) => self.gave_up(why, now),
        }
    }

    fn round_ended(&mut self, end: AnswerEnd, now: u64) {
        let ending = match end.stop() {
            Stop::Completed => Ending::new(EndState::Completed),
            Stop::Truncated => Ending {
                is_truncated: true,
                ..Ending::new(EndState::Completed)
            },
            Stop::Declined => Ending::new(EndState::Declined),
            Stop::ToolCalls if self.is_recovered => Ending::new(EndState::Interrupted),
            Stop::ToolCalls if self.is_stop_asked => Ending::new(EndState::Stopped),
            Stop::ToolCalls => {
                self.start_calls(end.into_message(), now);
                return;
            }
        };
        self.end(ending, now);
    }

    fn start_calls(&mut self, answer: WordedJson, now: u64) {
        let Phase::Asking(asking) = &self.phase else {
            return;
        };
        let Some(calls) = AbilityCall::parsed(&answer) else {
            self.told.push(Told::Fault(Fault::Call));
            self.end(Ending::failed(EndCode::InvalidAnswer), now);
            return;
        };

        self.phase = Phase::Calling(Calling {
            asked_in: asking.call().clone(),
            answer,
            left: calls.into(),
            stage: Stage::New,
            results: Vec::new(),
        });
    }

    fn gave_up(&mut self, why: NoAnswer, now: u64) {
        let (admission, is_only_read) = match &self.phase {
            Phase::Asking(asking) => (asking.admission(), asking.is_only_read()),
            Phase::Opening
            | Phase::Recovering
            | Phase::Uploading(_)
            | Phase::KeepingRound(_)
            | Phase::Calling(_)
            | Phase::Ending(_)
            | Phase::Over(_) => (Admission::None, false),
        };

        // The words may never have arrived, so a read that finds no such call is nobody's fault.
        let is_unknown = why == NoAnswer::Refused(CallRefusal::CallUnknown);
        if is_only_read && is_unknown {
            self.end(Ending::new(EndState::Interrupted), now);
            return;
        }

        let code = match why {
            NoAnswer::Offline => None,
            NoAnswer::PassRefused(refusal) => Some(EndCode::Pass(refusal)),
            NoAnswer::Refused(refusal) => Some(EndCode::Call(refusal)),
            NoAnswer::TimedOut => Some(EndCode::AnswerTimeout),
            NoAnswer::Unreadable => Some(EndCode::InvalidAnswer),
        };
        let is_defect = match why {
            NoAnswer::Refused(refusal) => refusal.is_defect(),
            NoAnswer::Unreadable => true,
            NoAnswer::Offline | NoAnswer::PassRefused(_) | NoAnswer::TimedOut => false,
        };
        if is_defect {
            self.told.push(Told::Fault(Fault::Call));
        }

        let ending = match code {
            Some(code) => self.failed_or_interrupted(code),
            None => Ending::new(EndState::Interrupted),
        };
        let is_untaken = self.rounds <= 1 && admission == Admission::None;
        self.end(ending.withdrawn_if(is_untaken && !self.is_recovered), now);
    }

    fn product_failed(&mut self, failure: ProductFailure, now: u64) {
        if failure == ProductFailure::Fault {
            self.told.push(Told::Fault(Fault::Product));
        }

        let ending = match failure {
            ProductFailure::Gone => {
                let end = TurnEnd::new(EndState::Interrupted, self.text.clone(), false, None);
                self.finish(TurnOver::Gone, &end, now);
                return;
            }
            ProductFailure::StaleSeat => Ending::new(EndState::Interrupted),
            ProductFailure::Refused(code) => {
                let code = self.profile.refusal_code(code).into();
                self.failed_or_interrupted(EndCode::Product(code))
            }
            ProductFailure::RecordRefused | ProductFailure::Fault => {
                self.failed_or_interrupted(EndCode::HostFault)
            }
        };
        self.end(ending, now);
    }

    // Why a recovered turn has no answer is of no use to anybody any more.
    fn failed_or_interrupted(&self, code: EndCode) -> Ending {
        match self.is_recovered {
            true => Ending::new(EndState::Interrupted),
            false => Ending::failed(code),
        }
    }

    // Goes as far as it can without the product, the service or the clock.
    fn settle(&mut self, now: u64) {
        while let Phase::Calling(calling) = &mut self.phase {
            let next_call = calling.left.front();
            match (calling.stage, next_call) {
                (Stage::New | Stage::Rule(ProductRule::Seat), _) if self.is_stop_asked => {
                    self.end(Ending::new(EndState::Stopped), now);
                }
                (Stage::New, None) => self.finish_calls(now),
                (Stage::New, Some(call)) if self.profile.tool(call.name()).is_none() => {
                    self.refuse_call(AbilityRefusal::new(Gate::NOT_OFFERED));
                }
                (Stage::New, Some(_)) => calling.stage = Stage::Rule(ProductRule::Seat),
                (Stage::Run, _) if self.is_stop_asked => {
                    self.refuse_call(AbilityRefusal::new(Gate::STOPPED))
                }
                (Stage::Rule(_) | Stage::Run | Stage::Elsewhere, _) => return,
            }
        }

        let is_stopped = self.is_stop_asked
            && match &self.phase {
                Phase::Opening | Phase::Uploading(_) | Phase::KeepingRound(_) => true,
                Phase::Asking(asking) => !asking.has_left() || asking.is_asking_again(),
                Phase::Recovering | Phase::Calling(_) | Phase::Ending(_) | Phase::Over(_) => false,
            };
        if is_stopped {
            let state = match self.is_recovered {
                true => EndState::Interrupted,
                false => EndState::Stopped,
            };
            self.end(Ending::new(state), now);
        }
    }

    // Before it ran, which is counted.
    fn refuse_call(&mut self, refusal: AbilityRefusal) {
        self.refusals += 1;
        self.answer_call(&AbilityResult::Refused(refusal));
    }

    fn answer_call(&mut self, result: &AbilityResult) {
        let Phase::Calling(calling) = &mut self.phase else {
            return;
        };
        let Some(call) = calling.left.pop_front() else {
            return;
        };
        calling.stage = Stage::New;

        let (content, refused) = match result {
            AbilityResult::Done(words) => {
                self.gate.count_success(&self.profile, call.name());
                (words.as_str().to_owned(), None)
            }
            AbilityResult::Refused(refusal) => (
                Canonical::new(&self.profile.refusal(refusal)).into_string(),
                Some(self.profile.refusal_code(refusal.code())),
            ),
        };
        let name = self.profile.tool(call.name()).map(|tool| tool.name().into());
        self.told.push(Told::Ability {
            name,
            refused: refused.map(Box::from),
        });

        let answered = ObjectBuilder::new()
            .str("id", call.id())
            .str("content", &content)
            .bool("isError", refused.is_some())
            .object();
        calling.results.push(WordedJson::new(answered));
    }

    fn finish_calls(&mut self, now: u64) {
        let unlucky = Phase::Ending(Ending::failed(EndCode::HostFault));
        let Phase::Calling(calling) = mem::replace(&mut self.phase, unlucky) else {
            return;
        };
        if let Some((_, conversation)) = &mut self.opened {
            conversation.add_round(calling.answer, calling.results);
        }
        self.start_round(now);
    }

    // A turn that never came onto a record has none to end.
    fn end(&mut self, ending: Ending, now: u64) {
        if self.is_on_record {
            self.phase = Phase::Ending(ending);
            return;
        }

        let text = self.text.clone();
        let end = TurnEnd::new(ending.state, text, ending.is_truncated, ending.code);
        self.finish(TurnOver::Unrecorded(end.clone()), &end, now);
    }

    fn finish(&mut self, over: TurnOver, end: &TurnEnd, now: u64) {
        let end = match &over {
            TurnOver::Recorded(taken) => taken,
            TurnOver::Withdrawn { .. } | TurnOver::Unrecorded(_) | TurnOver::Gone => end,
        };
        self.told.push(Told::Turn(TurnTold {
            state: end.state(),
            seat: self.seat,
            is_truncated: end.is_truncated(),
            code: end.code().cloned(),
            rounds: self.rounds,
            runs: self.gate.runs(),
            refusals: self.refusals,
            answer_bytes: end.text().as_str().len(),
            duration_ms: now.saturating_sub(self.started_at),
        }));
        self.phase = Phase::Over(over);
    }
}
