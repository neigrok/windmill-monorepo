use device_coach::changes::Changes;
use std::collections::BTreeSet;

use device_coach::asked::{ChatDraft, ChatRow};
use device_coach::picture::{PictureFiles, PictureRow};
use device_kit::draft::Draft;
use sync_core::json::ObjectBuilder;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::chat::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::ReadError;

// Keeps what is typed in a chat until it is sent, on this phone alone. In a conversation that was deleted nothing is kept.
#[derive(Clone)]
pub struct KeepChatDraft {
    chat: Chat,
    draft: ChatDraft,
    // The picture beside the words, where the phone has none of it yet.
    picture: Option<PictureFiles>,
}

impl KeepChatDraft {
    pub fn new(chat: Chat, draft: ChatDraft, picture: Option<PictureFiles>) -> KeepChatDraft {
        KeepChatDraft {
            chat,
            draft,
            picture,
        }
    }

    // What the chat holds once this is kept.
    fn kept(&self, was: &ChatRow, is_gone: bool) -> ChatRow {
        match is_gone {
            true => ChatRow::default(),
            false => was.clone().with_typed(Some(&self.draft)),
        }
    }

    // A picture that leaves the draft goes, unless a message or another chat still names it.
    pub fn decision(
        &self,
        was: &ChatRow,
        is_gone: bool,
        named_elsewhere: &BTreeSet<String>,
    ) -> Decision<()> {
        let kept = self.kept(was, is_gone);
        let picture = kept.typed().and_then(ChatDraft::picture);
        let brought = picture.map(PictureRow::key).zip(self.picture.as_ref());
        if kept == *was && brought.is_none() {
            return Decision::unchanged(());
        }

        let row = kept.fields().map(ObjectBuilder::object);
        let draft = Draft::new().with_device_row(&self.chat.row_key(), row);
        let is_left = |left: &&str| {
            !kept.pictures().any(|picture| picture == *left) && !named_elsewhere.contains(*left)
        };
        let draft = was.pictures().filter(is_left).fold(draft, |draft, left| {
            draft.with_device_row(&PictureRow::key(left), None)
        });
        let draft = match brought {
            Some((key, files)) => draft.with_device_row(&key, Some(files.row())),
            None => draft,
        };
        Decision::new((), draft)
    }
}

impl CoachAct for KeepChatDraft {
    type Made = ();

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        let mut reading = CoachReading::new(desk.store())?;
        let was = reading.chat_row(&self.chat)?;
        let is_gone = match self.chat.thread() {
            Some(thread) => reading.thread(thread)?.is_none(),
            None => false,
        };

        // Every message is read for the names, and this is asked at each letter: so only where a picture leaves.
        let kept = self.kept(&was, is_gone);
        let is_leaving = |held: &str| !kept.pictures().any(|picture| picture == held);
        let named_elsewhere = match was.pictures().any(is_leaving) {
            true => reading.named_pictures(Some(&self.chat))?,
            false => BTreeSet::new(),
        };

        Ok(self.decision(&was, is_gone, &named_elsewhere))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::CaseFile;
    use crate::records::GymScope;

    #[test]
    fn a_picture_that_leaves_what_was_typed_goes_unless_something_else_names_it() {
        let file = CaseFile::new("[]");
        let gym = GymScope::new().unwrap();
        let written = |draft: Draft| draft.gesture(file.registry(), gym.scope()).unwrap();

        let was = ChatDraft::new("Big task?".to_owned(), Some("old-picture".to_owned()));
        let held = ChatRow::default().with_typed(Some(&was));
        let now = ChatDraft::new("Big task?".to_owned(), Some("new-picture".to_owned()));
        let files = PictureFiles::new("image/jpeg", vec![1, 2, 3], vec![4, 5]);
        let row = files.row();
        let elsewhere = BTreeSet::from(["old-picture".to_owned()]);
        let keep = KeepChatDraft::new(Chat::New, now.clone(), Some(files.clone()));
        let kept = |is_gone: bool, named: &BTreeSet<String>| {
            written(keep.decision(&held, is_gone, named).into_parts().1)
        };

        let both = || {
            Draft::new()
                .with_device_row("chatDrafts:new", Some(now.row()))
                .with_device_row("picture:new-picture", Some(row.clone()))
        };
        let without_old = both().with_device_row("picture:old-picture", None);
        assert_eq!(kept(false, &elsewhere), written(both()));
        assert_eq!(kept(false, &BTreeSet::new()), written(without_old));

        // In a conversation that is gone nothing is kept, and what was typed there goes.
        let nothing = Draft::new().with_device_row("chatDrafts:new", None);
        assert_eq!(kept(true, &elsewhere), written(nothing));

        let same = KeepChatDraft::new(Chat::New, was.clone(), None);
        let unchanged = same.decision(&held, false, &elsewhere);
        assert!(unchanged.into_parts().1.is_empty());

        // Its bytes may come after its name.
        let brought = KeepChatDraft::new(Chat::New, was.clone(), Some(files));
        let brought = brought.decision(&held, false, &elsewhere).into_parts().1;
        let expected = Draft::new()
            .with_device_row("chatDrafts:new", Some(was.row()))
            .with_device_row("picture:old-picture", Some(row));
        assert_eq!(written(brought), written(expected));
    }
}
