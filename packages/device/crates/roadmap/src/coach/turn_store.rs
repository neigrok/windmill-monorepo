use std::mem;
use std::sync::Arc;

use device_coach::changes::{Changes, TurnChanges};
use device_coach::product::ProductFailure;
use device_kit::acts::Outcome;
use device_kit::clock::Clock;
use device_kit::errors::{StoreError, WriteEnd};
use sync_replica::errors::Refusal as StoreRefusal;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::LocalRefusal;
use sync_replica_sqlite::errors::{CallError, TurnError};
use sync_replica_sqlite::function::{ReadingFunction, WritePlan};

use crate::acts::act::RoadmapAct;
use crate::coach::profile::CoachWordsFault;
use crate::coach::proposals::forget_replaced_words::ForgetReplacedWords;
use crate::coach::readings::{AnswerRead, AnsweredRead};
use crate::coach::records::cut_write_short::CutWriteShort;
use crate::coach::records::end_turn::EndTurn;
use crate::coach::records::fail_turn::FailTurn;
use crate::coach::records::finish_write::FinishWrite;
use crate::coach::records::forget_chat_drafts::ForgetChatDrafts;
use crate::coach::records::forget_turn::ForgetTurn;
use crate::coach::records::keep_round::KeepRound;
use crate::coach::records::open_turn::OpenTurn;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::recover_turns::RecoverTurns;
use crate::coach::records::run_proposal::RunProposal;
use crate::coach::records::run_write::RunWrite;
use crate::coach::records::show_text::ShowText;
use crate::coach::records::sweep_pictures::SweepPictures;
use crate::coach::records::withdraw_turn::WithdrawTurn;
use crate::coach::refusal::RefusalCode;
use crate::errors::Unreadable;
use crate::roadmaps::Roadmaps;

// An act that a turn of Coach's may do. What the person alone decides is none of these: a proposal is applied, reviewed and rejected through the roadmaps, and never through a turn.
pub trait TurnAct: RoadmapAct {
    const CHANGES: Changes;
}

impl TurnAct for OpenTurn {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for RecoverTurns {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for KeepRound {
    const CHANGES: Changes = Changes::AnswerText;
}
impl TurnAct for ShowText {
    const CHANGES: Changes = Changes::AnswerText;
}
impl TurnAct for RunWrite {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for FinishWrite {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for CutWriteShort {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for RunProposal {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for EndTurn {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for FailTurn {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for ForgetTurn {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for WithdrawTurn {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for SweepPictures {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for ForgetChatDrafts {
    const CHANGES: Changes = Changes::Product;
}
impl TurnAct for ForgetReplacedWords {
    const CHANGES: Changes = Changes::Product;
}

// What went wrong under a turn, for the app to report. None of it holds a word a person or a model wrote.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnFault {
    Store(StoreError),
    Unreadable(Unreadable),
    NotTaken(LocalRefusal),
    Words(CoachWordsFault),
    // A record of the turn's own that a rule refused, by the word that rule goes by.
    Record(&'static str),
    // The question's words were sent, and its picture was not: the phone's row of it is gone or cannot be read.
    MissingPicture,
}

impl TurnFault {
    // Whether the write itself is at fault, and by which code a call that asked for it is refused. None where the store is.
    pub fn refusal_code(&self) -> Option<RefusalCode> {
        match self {
            TurnFault::NotTaken(LocalRefusal::ScopeDead) => Some(RefusalCode::UnknownRoadmap),
            TurnFault::NotTaken(LocalRefusal::Cap { .. } | LocalRefusal::TooLarge) => {
                Some(RefusalCode::OverLimit)
            }
            TurnFault::Store(error) if error.is_of_the_write() => Some(RefusalCode::InvalidInput),
            TurnFault::Store(_)
            | TurnFault::Unreadable(_)
            | TurnFault::Words(_)
            | TurnFault::Record(_)
            | TurnFault::MissingPicture => None,
        }
    }

    fn failure(&self) -> ProductFailure {
        if self.is_of_another_seat() {
            return ProductFailure::StaleSeat;
        }

        match (self.refusal_code(), self) {
            (Some(_), _) | (None, TurnFault::Record(_)) => ProductFailure::RecordRefused,
            (
                None,
                TurnFault::Store(_)
                | TurnFault::Unreadable(_)
                | TurnFault::NotTaken(_)
                | TurnFault::Words(_)
                | TurnFault::MissingPicture,
            ) => ProductFailure::Fault,
        }
    }

    // Somebody else's data is on the phone now, which is nothing gone wrong.
    fn is_of_another_seat(&self) -> bool {
        let TurnFault::Store(StoreError::Call(CallError::Failed(TurnError::Refused(refusal)))) =
            self
        else {
            return false;
        };

        match refusal {
            StoreRefusal::ReplicaChanged | StoreRefusal::NotWritable => true,
            StoreRefusal::StoreNotEmpty { .. }
            | StoreRefusal::SignedIn
            | StoreRefusal::SignedOut
            | StoreRefusal::SignOutOpen
            | StoreRefusal::SignOutEnded
            | StoreRefusal::NotDormant
            | StoreRefusal::DeviceRowsDiffer
            | StoreRefusal::Misanswered(_)
            | StoreRefusal::UnreadAnswer
            | StoreRefusal::Malformed(_) => false,
        }
    }
}

// The phone's store as one turn uses it: every write is held to the person whose turn it is, and what goes wrong is kept for the app to report.
pub struct TurnStore {
    roadmaps: Arc<Roadmaps>,
    clock: Box<dyn Clock>,
    binding: Option<Binding>,
    faults: Vec<TurnFault>,
    changes: TurnChanges,
}

impl TurnStore {
    pub fn new(
        roadmaps: Arc<Roadmaps>,
        clock: Box<dyn Clock>,
        binding: Option<Binding>,
    ) -> TurnStore {
        TurnStore {
            roadmaps,
            clock,
            binding,
            faults: Vec::new(),
            changes: TurnChanges::default(),
        }
    }

    pub fn roadmaps(&self) -> &Roadmaps {
        &self.roadmaps
    }

    pub fn now(&self) -> u64 {
        self.clock.now().wall()
    }

    pub fn take_faults(&mut self) -> Vec<TurnFault> {
        mem::take(&mut self.faults)
    }

    pub fn changes(&self) -> &TurnChanges {
        &self.changes
    }

    // Whether anything but the words of the answer was written since this was asked last.
    pub fn take_product_change(&mut self) -> bool {
        self.changes.take_product_change()
    }

    // Keeps what went wrong, and answers what the turn is to make of it.
    pub fn report(&mut self, fault: TurnFault) -> ProductFailure {
        let failure = fault.failure();
        if failure != ProductFailure::StaleSeat {
            self.faults.push(fault);
        }

        failure
    }

    pub fn read<A, F>(&mut self, function: F) -> Result<A, ProductFailure>
    where
        F: ReadingFunction<Answer = Result<A, Unreadable>> + Clone,
    {
        match self.roadmaps.store().read(function).map(|read| read.into_parts().0) {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(unreadable)) => Err(self.report(TurnFault::Unreadable(unreadable))),
            Err(error) => Err(self.report(TurnFault::Store(error))),
        }
    }

    // An answer to the model, which is told of nobody's roadmaps but those of the person who asked.
    pub fn answer(&mut self, read: AnswerRead) -> Result<AnsweredRead, ProductFailure> {
        let held = self.read(read)?;
        if held.binding() != self.binding.as_ref() {
            return Err(ProductFailure::StaleSeat);
        }

        Ok(held.into_shown())
    }

    pub fn act<A: TurnAct>(&mut self, act: A) -> Result<A::Made, TurnFault>
    where
        A::Made: Clone,
    {
        let plan = WritePlan::new(self.binding.clone(), self.clock.now());

        self.changes.note(A::CHANGES);
        let acted = self.roadmaps.act(plan, act).map_err(TurnFault::Store)?;
        match acted.outcome() {
            Outcome::Done(made) => Ok(made),
            Outcome::NotTaken(refusal) => Err(TurnFault::NotTaken(refusal)),
            Outcome::Unreadable(unreadable) => Err(TurnFault::Unreadable(unreadable)),
            Outcome::Refused(_) => {
                unreachable!("an act on a turn's records makes its refusals known")
            }
        }
    }

    // The same of an act that finds its own work done: it is made once more where the store does not know whether it was.
    pub fn settle<A: TurnAct>(&mut self, act: A) -> Result<A::Made, TurnFault>
    where
        A::Made: Clone,
    {
        match self.act(act.clone()) {
            Err(TurnFault::Store(error)) if error.write_end() == WriteEnd::NotKnown => {
                self.act(act)
            }
            settled => settled,
        }
    }

    // What the turn is to make of a record that a rule refused.
    pub fn refused(&mut self, refusal: &RecordRefusal) -> ProductFailure {
        match refusal {
            RecordRefusal::GoneThread(_)
            | RecordRefusal::GoneMessage(_)
            | RecordRefusal::Final(_) => ProductFailure::Gone,
            RecordRefusal::GoneProposal(_)
            | RecordRefusal::GoneRoadmap(_)
            | RecordRefusal::RoadmapUnavailable(_)
            | RecordRefusal::RoadmapNotReady(_)
            | RecordRefusal::FullRoadmap(_) => {
                unreachable!("no turn decides a proposal")
            }
            RecordRefusal::QuestionTooLong { .. }
            | RecordRefusal::BlankQuestion
            | RecordRefusal::TooManyPictures
            | RecordRefusal::Title(_)
            | RecordRefusal::AnswerTooLong { .. }
            | RecordRefusal::NotACode => self.report(TurnFault::Record(refusal.name())),
        }
    }
}

#[cfg(test)]
mod tests {
    use device_kit::errors::StoreError;
    use sync_replica_sqlite::errors::{CallError, FileFault};

    use super::*;

    #[test]
    fn a_write_is_refused_by_a_code_only_where_the_write_itself_is_at_fault() {
        let cap = LocalRefusal::Cap {
            type_name: "node".into(),
            cap: 10_000,
        };
        let unsettled = StoreError::Call(CallError::Unsettled(FileFault::Unsettled { code: 1034 }));
        let faults = [
            TurnFault::NotTaken(LocalRefusal::ScopeDead),
            TurnFault::NotTaken(cap),
            TurnFault::NotTaken(LocalRefusal::TooLarge),
            TurnFault::Store(unsettled),
            TurnFault::Record("not-a-code"),
        ];

        let told =
            faults.map(|fault| (fault.refusal_code().map(RefusalCode::name), fault.failure()));

        assert_eq!(
            told,
            [
                (Some("unknown-roadmap"), ProductFailure::RecordRefused),
                (Some("over-limit"), ProductFailure::RecordRefused),
                (Some("over-limit"), ProductFailure::RecordRefused),
                (None, ProductFailure::Fault),
                (None, ProductFailure::RecordRefused),
            ]
        );
    }
}
