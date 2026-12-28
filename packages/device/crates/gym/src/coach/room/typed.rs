use device_coach::asked::ChatDraft;
use device_kit::picture_row::PictureBytes;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::records::chat::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::{ReadError, Unreadable};

// What is typed in a chat and not sent, with the picture beside it as the person chose it.
#[derive(Clone, PartialEq, Eq)]
pub struct TypedQuestion {
    draft: ChatDraft,
    // None of a draft that names a picture where this phone has it no more.
    picture: Option<PictureBytes>,
}

impl TypedQuestion {
    pub fn new(draft: ChatDraft, picture: Option<PictureBytes>) -> TypedQuestion {
        TypedQuestion { draft, picture }
    }

    pub fn draft(&self) -> &ChatDraft {
        &self.draft
    }

    pub fn picture(&self) -> Option<&PictureBytes> {
        self.picture.as_ref()
    }
}

// None where nothing is typed.
#[derive(Clone)]
pub struct ReadTyped {
    chat: Chat,
}

impl ReadTyped {
    pub fn new(chat: Chat) -> ReadTyped {
        ReadTyped { chat }
    }

    fn typed(&self, store: &mut LentStore<'_, '_>) -> Result<Option<TypedQuestion>, ReadError> {
        let mut reading = CoachReading::new(store)?;
        let Some(draft) = reading.draft(&self.chat)? else {
            return Ok(None);
        };

        let picture = match draft.picture() {
            Some(picture) => reading.picture(picture)?,
            None => None,
        };
        Ok(Some(TypedQuestion::new(draft, picture)))
    }
}

impl ReadingFunction for ReadTyped {
    type Answer = Result<Option<TypedQuestion>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        ReadError::answered(self.typed(store))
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
        let picture =
            CoachReading::new(store).and_then(|mut reading| reading.picture(&self.picture));

        ReadError::answered(picture)
    }
}
