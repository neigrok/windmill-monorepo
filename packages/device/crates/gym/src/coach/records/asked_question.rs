use device_coach::asked::SentPicture;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::{Message, MessageState, Role};
use product_gym::ids::{MessageId, ThreadId};
use product_gym::time::EpochMillis;
use product_gym::values::EnteredText;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_mark::TurnMark;
use crate::records::{GymScope, Instant};

// The records one turn writes: its conversation, the question and the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnIds {
    thread: ThreadId,
    question: MessageId,
    answer: MessageId,
}

impl TurnIds {
    pub fn new(thread: ThreadId, question: MessageId, answer: MessageId) -> TurnIds {
        TurnIds {
            thread,
            question,
            answer,
        }
    }

    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub fn question(&self) -> &MessageId {
        &self.question
    }

    pub fn answer(&self) -> &MessageId {
        &self.answer
    }
}

// A question with its pictures, held to its bounds, as a turn is opened with it.
#[derive(Debug)]
pub struct AskedQuestion {
    text: String,
    pictures: Vec<SentPicture>,
}

impl AskedQuestion {
    const MAX_PICTURES: usize = 1;
    const MAX_MEDIA_TYPE_BYTES: usize = 255;
    // What a conversation is called that begins with a picture alone.
    const PICTURE_TITLE: &'static str = "Photo";

    pub fn new(text: String, pictures: Vec<SentPicture>) -> Result<AskedQuestion, RecordRefusal> {
        if text.len() > Message::MAX_QUESTION_BYTES {
            return Err(RecordRefusal::QuestionTooLong { bytes: text.len() });
        }
        if text.chars().all(EnteredText::is_blank_letter) && pictures.is_empty() {
            return Err(RecordRefusal::BlankQuestion);
        }
        if text.contains('\0') {
            return Err(RecordRefusal::QuestionNul);
        }
        if pictures.len() > AskedQuestion::MAX_PICTURES {
            return Err(RecordRefusal::TooManyPictures);
        }
        for picture in &pictures {
            // A picture goes by an id of the one form a message has.
            if MessageId::new(picture.id()).is_err() {
                return Err(RecordRefusal::PictureId);
            }
            if !(1..=AskedQuestion::MAX_MEDIA_TYPE_BYTES).contains(&picture.media_type().len()) {
                return Err(RecordRefusal::PictureMediaType);
            }
        }

        Ok(AskedQuestion { text, pictures })
    }

    // The question, the answer that is about to begin and the phone's mark of it, in one write, with the conversation where it is new.
    pub fn opening(&self, ids: &TurnIds, is_new: bool, replica: &str, now: EpochMillis) -> Draft {
        let text = |text: &str| Json::String(text.into());

        let mut draft = Draft::new();
        if is_new {
            let title = match self.text.chars().all(EnteredText::is_blank_letter) {
                true => AskedQuestion::PICTURE_TITLE,
                false => &self.text,
            };
            let thread = RecordId::named(ids.thread.as_str());
            let thread = RecordWrite::create(GymScope::THREAD, thread);
            draft = draft.with(thread.with_value("title", text(title)));
        }

        let message = |id: &MessageId, role: Role, said: &str| {
            RecordWrite::create(GymScope::MESSAGE, RecordId::named(id.as_str()))
                .with_value("threadId", text(ids.thread.as_str()))
                .with_value("role", text(role.name()))
                .with_value("at", Instant::written(now))
                .with_value("text", text(said))
        };
        let question = message(&ids.question, Role::Lifter, &self.text);
        let question = match self.pictures.is_empty() {
            true => question,
            false => {
                let pictures = self.pictures.iter().map(SentPicture::json);
                question.with_value("pictures", Json::Array(pictures.collect()))
            }
        };
        let answer = message(&ids.answer, Role::Coach, "")
            .with_value("replica", text(replica))
            .with_value("state", text(MessageState::Running.name()))
            .with_value("truncated", Json::Bool(false))
            .with_value("calls", Json::Array([].into()));

        let draft = draft.with(question).with(answer);
        draft.with_device_row(TurnMark::TURN, Some(text(ids.answer.as_str())))
    }
}
