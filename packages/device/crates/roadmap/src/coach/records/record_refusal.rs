use product_roadmap::errors::TextError;
use product_roadmap::ids::{MessageId, ThreadId};

// Why a record of Coach's is not written, told before anything is. None of it holds a word anybody wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordRefusal {
    GoneThread(ThreadId),
    // There is no such message, or it is not one of Coach's.
    GoneMessage(MessageId),
    // Another replica writes the turn, or its writer has ended it.
    Final(MessageId),
    QuestionTooLong { bytes: usize },
    // There is nothing in it, and no picture beside it.
    BlankQuestion,
    TooManyPictures,
    Title(TextError),
    AnswerTooLong { bytes: usize },
    // A turn ends by a code, and this is none.
    NotACode,
}

impl RecordRefusal {
    pub fn name(&self) -> &'static str {
        match self {
            RecordRefusal::GoneThread(_) => "gone-thread",
            RecordRefusal::GoneMessage(_) => "gone-message",
            RecordRefusal::Final(_) => "turn-final",
            RecordRefusal::QuestionTooLong { .. } => "question-too-long",
            RecordRefusal::BlankQuestion => "blank-question",
            RecordRefusal::TooManyPictures => "too-many-pictures",
            RecordRefusal::Title(_) => "title",
            RecordRefusal::AnswerTooLong { .. } => "answer-too-long",
            RecordRefusal::NotACode => "not-a-code",
        }
    }
}
