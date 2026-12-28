use device_coach::asked::ChatDraft;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::picture_row::PictureRow;
use sync_core::id::RecordId;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::asked_question::TurnIds;
use crate::coach::records::chat::Chat;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_mark::TurnMark;
use crate::errors::ReadError;
use crate::records::GymScope;

// A conversation as a withdrawal finds it: whether it is drawn, and what it holds beneath a delete that can still be undone.
pub struct WithdrawnFrom {
    is_drawn: bool,
    messages: Vec<CoachMessage>,
    mark: TurnMark,
}

impl WithdrawnFrom {
    pub fn new(is_drawn: bool, messages: Vec<CoachMessage>, mark: TurnMark) -> WithdrawnFrom {
        WithdrawnFrom {
            is_drawn,
            messages,
            mark,
        }
    }
}

// What stands in the drafts that a question may go back to.
#[derive(Clone, Default)]
pub struct TypedSince {
    in_thread: Option<ChatDraft>,
    in_new: Option<ChatDraft>,
}

impl TypedSince {
    pub fn new(in_thread: Option<ChatDraft>, in_new: Option<ChatDraft>) -> TypedSince {
        TypedSince { in_thread, in_new }
    }
}

// A turn of which nothing was taken never happened. Its two messages go, its conversation where that held nothing else, and the question stands in a draft again, all at once.
#[derive(Clone)]
pub struct WithdrawTurn {
    ids: TurnIds,
    asked: ChatDraft,
}

impl WithdrawTurn {
    pub fn new(ids: TurnIds, asked: ChatDraft) -> WithdrawTurn {
        WithdrawTurn { ids, asked }
    }

    fn is_of_turn(&self, message: &CoachMessage) -> bool {
        let id = message.message().id();

        id == self.ids.question() || id == self.ids.answer()
    }

    // Where the question goes back to: the conversation while there is one, or the one that is not begun.
    fn chat(&self, from: &WithdrawnFrom) -> Chat {
        let is_left = from.messages.iter().any(|message| !self.is_of_turn(message));

        match from.is_drawn && is_left {
            true => Chat::In(self.ids.thread().clone()),
            false => Chat::New,
        }
    }

    // What goes. The rows of its pictures go too, but for one that is named still.
    pub fn removal(&self, from: &WithdrawnFrom, named: Option<&str>) -> Draft {
        let withdrawn: Vec<&CoachMessage> =
            from.messages.iter().filter(|message| self.is_of_turn(message)).collect();
        let delete = |type_name, id: &str| RecordWrite::delete(type_name, RecordId::named(id));

        let draft = withdrawn.iter().fold(Draft::new(), |draft, message| {
            draft.with(delete(GymScope::MESSAGE, message.message().id().as_str()))
        });
        let draft = match from.is_drawn && withdrawn.len() == from.messages.len() {
            true => draft.with(delete(GymScope::THREAD, self.ids.thread().as_str())),
            false => draft,
        };

        let named = named.map(PictureRow::key);
        let pictures = withdrawn.iter().flat_map(|message| message.picture_rows());
        let pictures = pictures.filter(|key| Some(key) != named.as_ref());
        let draft = pictures.fold(draft, |draft, key| draft.with_device_row(&key, None));
        TurnMark::cleared(draft)
    }

    // A turn this phone marks no more was withdrawn already, and gives nothing back twice. One that made something stays. The picture stays with the words, and nothing typed since is lost.
    pub fn decision(
        &self,
        from: &WithdrawnFrom,
        typed: TypedSince,
    ) -> Decision<Result<Chat, RecordRefusal>> {
        let chat = self.chat(from);
        if !from.mark.names(self.ids.answer()) {
            return Decision::unchanged(Ok(chat));
        }
        let answer = from.messages.iter().find(|held| held.message().id() == self.ids.answer());
        let made = answer.and_then(CoachMessage::calls).map(|calls| calls.receipt());
        if made.is_some_and(|made| !made.results().is_empty()) {
            return Decision::unchanged(Err(RecordRefusal::TurnWrote));
        }

        let in_new = typed.in_new.filter(|_| chat == Chat::New);
        let later = typed.in_thread.iter().chain(&in_new).cloned();
        let asked = later.fold(self.asked.clone(), ChatDraft::followed_by);
        let draft = self.removal(from, asked.picture());
        let draft = match (&chat, &typed.in_thread) {
            (Chat::New, Some(_)) => {
                let left = Chat::In(self.ids.thread().clone());
                draft.with_device_row(&left.row_key(), None)
            }
            (Chat::New, None) | (Chat::In(_), _) => draft,
        };
        let draft = draft.with_device_row(&chat.row_key(), Some(asked.row()));
        Decision::new(Ok(chat), draft)
    }
}

impl CoachAct for WithdrawTurn {
    type Made = Result<Chat, RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let mut reading = CoachReading::new(desk.store())?;
        let from = WithdrawnFrom::new(
            reading.thread(self.ids.thread())?.is_some(),
            reading.messages(self.ids.thread(), ViewKind::Stored)?,
            reading.mark()?,
        );
        let typed = TypedSince::new(
            reading.draft(&Chat::In(self.ids.thread().clone()))?,
            reading.draft(&Chat::New)?,
        );

        Ok(self.decision(&from, typed))
    }
}
