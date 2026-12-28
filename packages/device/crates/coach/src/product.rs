use device_ai::ids::CallId;
use device_ai::service::Picture;
use device_ai::words::Words;

use crate::call::{AbilityCall, AbilityResult};
use crate::end::TurnEnd;

// What a person asked, as it stands on their record while the turn runs, and as it goes back to them if nothing of it was taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    words: Words,
    pictures: Vec<Picture>,
}

impl Question {
    pub fn new(words: Words, pictures: Vec<Picture>) -> Question {
        Question { words, pictures }
    }

    pub fn words(&self) -> &Words {
        &self.words
    }

    pub fn pictures(&self) -> &[Picture] {
        &self.pictures
    }
}

// What the product tells the model at first, read as the turn's records were written.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenedTurn {
    question: Question,
    history: Words,
    context: Vec<Words>,
}

impl OpenedTurn {
    pub fn new(question: Question, history: Words, context: Vec<Words>) -> OpenedTurn {
        OpenedTurn {
            question,
            history,
            context,
        }
    }

    pub fn question(&self) -> &Question {
        &self.question
    }

    pub fn history(&self) -> &Words {
        &self.history
    }

    pub fn context(&self) -> &[Words] {
        &self.context
    }

    pub(crate) fn into_question(self) -> Question {
        self.question
    }
}

// The round in flight, by which a later process finds its answer: its call, and the bytes of text that came before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundMark {
    call: CallId,
    bytes_before: usize,
}

impl RoundMark {
    pub fn new(call: CallId, bytes_before: usize) -> RoundMark {
        RoundMark { call, bytes_before }
    }

    pub fn call(&self) -> &CallId {
        &self.call
    }

    pub fn bytes_before(&self) -> usize {
        self.bytes_before
    }
}

// A turn that an earlier process left running, as its records and its mark hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkedTurn {
    text: Words,
    round: Option<RoundMark>,
}

impl MarkedTurn {
    pub fn new(text: Words, round: Option<RoundMark>) -> MarkedTurn {
        MarkedTurn { text, round }
    }

    pub(crate) fn into_parts(self) -> (Words, Option<RoundMark>) {
        (self.text, self.round)
    }
}

// The product's own device row that a withdrawn question went back to, by its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftRow(Box<str>);

impl DraftRow {
    pub fn new(key: &str) -> DraftRow {
        DraftRow(key.into())
    }

    pub fn key(&self) -> &str {
        &self.0
    }
}

// Why the product did not do what the turn asked of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductFailure {
    // The turn's record was deleted, here or on another device.
    Gone,
    // Another person's data is on the phone now.
    StaleSeat,
    // By one of the profile's codes.
    Refused(&'static str),
    // The record refused what the turn wrote, which the product has reported.
    RecordRefused,
    // Anything nobody expected, a store that does not open among them.
    Fault,
}

// The records of one turn, for as long as it runs. Every method is one commit, held to the turn's own person and record, and an error means that nothing was written.
pub trait TurnRecords {
    // The question, a running Coach message and a mark without a call. The same commit empties the draft the question came from.
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure>;

    // None where no running turn is marked.
    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure>;

    fn keep_round(&mut self, round: &RoundMark, text: &Words) -> Result<(), ProductFailure>;

    // The whole text so far. The product writes it at its own pace, so a call may write nothing.
    fn show(&mut self, text: &Words) -> Result<(), ProductFailure>;

    // The end and the mark's removal. The answer is the end the record took, which may be another.
    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure>;

    // The turn's records and its mark go, and the question goes back to a draft, all in one commit. The answer says to which.
    fn withdraw(&mut self, question: &Question) -> Result<DraftRow, ProductFailure>;
}

// The rules of the gate that only the product can answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductRule {
    Seat,
    Shape,
    Product,
}

// What the model may do in this product.
pub trait Abilities {
    // None where the rule lets the call through, or else one of the profile's codes.
    fn check(
        &mut self,
        rule: ProductRule,
        call: &AbilityCall,
    ) -> Result<Option<&'static str>, ProductFailure>;

    // In one commit. The call of the service and the ability's own id name this run and no other, so what it writes can carry them.
    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    Answered(AbilityResult),
    // It needs more than this phone, and its result is heard later.
    Elsewhere,
}
