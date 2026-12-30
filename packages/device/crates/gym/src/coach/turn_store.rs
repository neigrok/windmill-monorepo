use std::mem;
use std::sync::Arc;

use device_coach::product::ProductFailure;
use device_kit::acts::Outcome;
use device_kit::clock::Clock;
use device_kit::errors::{StoreError, WriteEnd};
use sync_replica::errors::Refusal as StoreRefusal;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::LocalRefusal;
use sync_replica_sqlite::errors::{CallError, TurnError};
use sync_replica_sqlite::function::{ReadingFunction, WritePlan};

use crate::coach::profile::CoachWordsFault;
use crate::coach::records::act::{Changes, CoachAct};
use crate::coach::records::record_refusal::RecordRefusal;
use crate::errors::Unreadable;
use crate::gym::Gym;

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
    // Whether what was written is at fault, and not the store: another write would be taken.
    pub fn is_of_the_write(&self) -> bool {
        match self {
            TurnFault::NotTaken(_) => true,
            TurnFault::Store(error) => error.is_of_the_write(),
            TurnFault::Unreadable(_)
            | TurnFault::Words(_)
            | TurnFault::Record(_)
            | TurnFault::MissingPicture => false,
        }
    }

    fn failure(&self) -> ProductFailure {
        if self.is_of_another_seat() {
            return ProductFailure::StaleSeat;
        }
        if self.is_of_the_write() {
            return ProductFailure::RecordRefused;
        }

        match self {
            TurnFault::Record(_) => ProductFailure::RecordRefused,
            TurnFault::Store(_)
            | TurnFault::Unreadable(_)
            | TurnFault::NotTaken(_)
            | TurnFault::Words(_)
            | TurnFault::MissingPicture => ProductFailure::Fault,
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
    gym: Arc<Gym>,
    clock: Box<dyn Clock>,
    binding: Option<Binding>,
    faults: Vec<TurnFault>,
    is_changed: bool,
    text_writes: u32,
}

impl TurnStore {
    pub fn new(gym: Arc<Gym>, clock: Box<dyn Clock>, binding: Option<Binding>) -> TurnStore {
        TurnStore {
            gym,
            clock,
            binding,
            faults: Vec::new(),
            is_changed: false,
            text_writes: 0,
        }
    }

    pub fn gym(&self) -> &Arc<Gym> {
        &self.gym
    }

    pub fn now(&self) -> u64 {
        self.clock.now().wall()
    }

    pub fn take_faults(&mut self) -> Vec<TurnFault> {
        mem::take(&mut self.faults)
    }

    // Whether anything but the words of an answer was written, or may have been, since this was asked last.
    pub fn take_change(&mut self) -> bool {
        mem::take(&mut self.is_changed)
    }

    // How often the words of the answer were written, or may have been.
    pub fn text_writes(&self) -> u32 {
        self.text_writes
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
        match self.gym.store().read(function).map(|read| read.into_parts().0) {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(unreadable)) => Err(self.report(TurnFault::Unreadable(unreadable))),
            Err(error) => Err(self.report(TurnFault::Store(error))),
        }
    }

    pub fn act<A>(&mut self, act: A) -> Result<A::Made, TurnFault>
    where
        A: CoachAct,
        A::Made: Clone,
    {
        let plan = WritePlan::new(self.binding.clone(), self.clock.now());

        match A::CHANGES {
            Changes::AnswerText => self.text_writes += 1,
            Changes::Gym => self.is_changed = true,
        }
        let acted = self.gym.coach_act(plan, act).map_err(TurnFault::Store)?;
        match acted.outcome() {
            Outcome::Done(made) => Ok(made),
            Outcome::NotTaken(refusal) => Err(TurnFault::NotTaken(refusal)),
            Outcome::Unreadable(unreadable) => Err(TurnFault::Unreadable(unreadable)),
            Outcome::Refused(never) => match never {},
        }
    }

    // The same of an act that finds its own work done: it is made once more where the store does not know whether it was.
    pub fn settle<A>(&mut self, act: A) -> Result<A::Made, TurnFault>
    where
        A: CoachAct,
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
            RecordRefusal::LogArriving => ProductFailure::Refused(refusal.name()),
            RecordRefusal::Unreadable(_)
            | RecordRefusal::QuestionTooLong { .. }
            | RecordRefusal::BlankQuestion
            | RecordRefusal::QuestionNul
            | RecordRefusal::TooManyPictures
            | RecordRefusal::PictureId
            | RecordRefusal::PictureMediaType
            | RecordRefusal::ReceiptTooLong { .. }
            | RecordRefusal::CallsFull
            | RecordRefusal::TurnWrote => self.report(TurnFault::Record(refusal.name())),
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_replica_sqlite::errors::FileFault;

    use super::*;

    #[test]
    fn a_turn_makes_of_a_fault_what_the_one_at_fault_says() {
        let refused = |refusal| {
            let error = CallError::Failed(TurnError::Refused(refusal));
            TurnFault::Store(StoreError::Call(error))
        };
        let unsettled = CallError::Unsettled(FileFault::Unsettled { code: 1034 });
        let faults = [
            TurnFault::NotTaken(LocalRefusal::TooLarge),
            refused(StoreRefusal::ReplicaChanged),
            refused(StoreRefusal::NotWritable),
            TurnFault::Store(StoreError::Call(unsettled)),
            TurnFault::Record("calls-full"),
            TurnFault::MissingPicture,
        ];

        let told = faults.map(|fault| (fault.is_of_the_write(), fault.failure()));

        assert_eq!(
            told,
            [
                (true, ProductFailure::RecordRefused),
                (false, ProductFailure::StaleSeat),
                (false, ProductFailure::StaleSeat),
                (false, ProductFailure::Fault),
                (false, ProductFailure::RecordRefused),
                (false, ProductFailure::Fault),
            ]
        );
    }
}
