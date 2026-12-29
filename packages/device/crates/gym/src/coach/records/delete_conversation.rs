use device_coach::asked::ChatRow;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::picture_row::PictureRow;
use product_gym::ids::ThreadId;
use sync_core::id::RecordId;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{Changes, CoachAct, Decision};
use crate::coach::records::chat::Chat;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_mark::TurnMark;
use crate::errors::ReadError;
use crate::records::GymScope;

// A conversation goes with its messages, a turn that still runs in it, and what only this phone kept of it: its pictures and what was typed there. What Coach proposed in it stays.
#[derive(Clone)]
pub struct DeleteConversation {
    thread: ThreadId,
}

impl DeleteConversation {
    pub fn new(thread: ThreadId) -> DeleteConversation {
        DeleteConversation { thread }
    }

    pub fn decision(
        &self,
        is_drawn: bool,
        messages: &[CoachMessage],
        mark: &TurnMark,
        typed: &ChatRow,
    ) -> Decision<()> {
        if !is_drawn {
            return Decision::unchanged(());
        }

        let delete = |type_name, id: &str| RecordWrite::delete(type_name, RecordId::named(id));
        let thread = Draft::new().with(delete(GymScope::THREAD, self.thread.as_str()));
        let draft = messages.iter().fold(thread, |draft, message| {
            draft.with(delete(GymScope::MESSAGE, message.message().id().as_str()))
        });

        let draft = match messages.iter().any(|message| mark.names(message.message().id())) {
            true => TurnMark::cleared(draft),
            false => draft,
        };
        let draft =
            messages.iter().flat_map(CoachMessage::picture_rows).fold(draft, |draft, picture| {
                draft.with_device_row(&picture, None)
            });
        if typed.is_empty() {
            return Decision::new((), draft);
        }

        let chat = Chat::In(self.thread.clone());
        let draft = draft.with_device_row(&chat.row_key(), None);
        let draft = typed.pictures().fold(draft, |draft, picture| {
            draft.with_device_row(&PictureRow::key(picture), None)
        });
        Decision::new((), draft)
    }
}

impl CoachAct for DeleteConversation {
    type Made = ();

    const CHANGES: Changes = Changes::Gym;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        let mut reading = CoachReading::new(desk.store())?;
        let is_drawn = reading.thread(&self.thread)?.is_some();
        let messages = reading.messages(&self.thread, ViewKind::Stored)?;
        let mark = reading.mark()?;
        let typed = reading.chat_row(&Chat::In(self.thread.clone()))?;

        Ok(self.decision(is_drawn, &messages, &mark, &typed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_that_is_gone_is_not_deleted_again() {
        let deletion = DeleteConversation::new(ThreadId::new("thread00000001").unwrap());

        let again = deletion.decision(false, &[], &TurnMark::new(None, None), &ChatRow::default());

        assert!(again.into_parts().1.is_empty());
    }
}
