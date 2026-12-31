use device_coach::asked::{ChatDraft, ChatField, TypedQuestion};
use device_coach::picture::PictureBytes;
use device_kit::acts::Held;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::records::chat_drafts::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// What stands in the field of a chat.
#[derive(Clone)]
pub struct ReadTyped {
    chat: Chat,
}

impl ReadTyped {
    pub fn new(chat: Chat) -> ReadTyped {
        ReadTyped { chat }
    }

    fn field(
        self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<ChatField<Chat>, ReadingError> {
        let mut reading = CoachReading::new(reading);
        let drafts = reading.drafts(&self.chat)?;
        let left = reading.left_steps(&self.chat, &drafts)?;
        let kept = drafts.chat(self.chat.step());
        let is_due = !left.is_empty() || kept.is_due();

        let picture = match kept.typed().and_then(ChatDraft::picture) {
            Some(picture) => reading.picture(picture)?,
            None => None,
        };
        let typed = kept.typed().cloned().map(|draft| TypedQuestion::new(draft, picture));
        Ok(ChatField::new(self.chat, typed, is_due))
    }
}

impl ReadingFunction for ReadTyped {
    type Answer = Result<Held<ChatField<Chat>>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let field = RoadmapReading::new(store).and_then(|mut reading| {
            let field = self.field(&mut reading)?;
            Ok(Held::new(reading.binding().cloned(), field))
        });

        ReadingError::answered(field)
    }
}

// A picture that a message names, as the person chose it. None on every phone but the one that sent it.
#[derive(Clone)]
pub struct ReadSentPicture {
    picture: String,
}

impl ReadSentPicture {
    pub fn new(picture: &str) -> ReadSentPicture {
        ReadSentPicture {
            picture: picture.to_owned(),
        }
    }
}

impl ReadingFunction for ReadSentPicture {
    type Answer = Result<Option<PictureBytes>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let picture = RoadmapReading::new(store)
            .and_then(|mut reading| CoachReading::new(&mut reading).picture(&self.picture));

        ReadingError::answered(picture)
    }
}
