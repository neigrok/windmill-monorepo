use product_gym::ids::{MessageId, ThreadId};

// Why a record of Coach's is not written, told before anything is. None of it holds a word anybody wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordRefusal {
    GoneThread(ThreadId),
    // There is no such message, or it is not one of Coach's.
    GoneMessage(MessageId),
    // Another phone writes the turn, or it was ended.
    Final(MessageId),
    // Its calls or its receipt are nothing this build reads, and no write goes over them.
    Unreadable(MessageId),
    QuestionTooLong { bytes: usize },
    // There is nothing in it, and no picture beside it.
    BlankQuestion,
    QuestionNul,
    TooManyPictures,
    PictureId,
    PictureMediaType,
    // The receipt is longer than a message keeps.
    ReceiptTooLong { bytes: usize },
    // The turn's calls leave no room for even the name of another.
    CallsFull,
    // Not all of the log is here yet, and Coach answers from the whole of it.
    LogArriving,
    // The turn made something that stands, so it did happen.
    TurnWrote,
}

impl RecordRefusal {
    pub fn name(&self) -> &'static str {
        match self {
            RecordRefusal::GoneThread(_) => "gone-thread",
            RecordRefusal::GoneMessage(_) => "gone-message",
            RecordRefusal::Final(_) => "turn-final",
            RecordRefusal::Unreadable(_) => "message-unreadable",
            RecordRefusal::QuestionTooLong { .. } => "question-too-long",
            RecordRefusal::BlankQuestion => "blank-question",
            RecordRefusal::QuestionNul => "question-nul",
            RecordRefusal::TooManyPictures => "too-many-pictures",
            RecordRefusal::PictureId => "picture-id",
            RecordRefusal::PictureMediaType => "picture-media-type",
            RecordRefusal::ReceiptTooLong { .. } => "receipt-too-long",
            RecordRefusal::CallsFull => "calls-full",
            RecordRefusal::LogArriving => "log-arriving",
            RecordRefusal::TurnWrote => "turn-wrote",
        }
    }
}
