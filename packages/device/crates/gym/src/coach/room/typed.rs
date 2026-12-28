use device_ai::ids::PictureId;
use device_coach::asked::ChatDraft;
use device_kit::acts::Held;
use device_kit::picture_row::{PictureBytes, PictureRow};
use sync_core::json::Json;
use sync_replica::queries::binding::BindingQuery;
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

// The field a person types to Coach in, as a chat keeps it.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatField {
    chat: Chat,
    // None where nothing is typed.
    typed: Option<TypedQuestion>,
    // Whether nothing is, and something waits to stand there.
    is_due: bool,
}

impl ChatField {
    pub fn new(chat: Chat, typed: Option<TypedQuestion>, is_due: bool) -> ChatField {
        ChatField {
            chat,
            typed,
            is_due,
        }
    }

    pub fn chat(&self) -> &Chat {
        &self.chat
    }

    pub fn typed(&self) -> Option<&TypedQuestion> {
        self.typed.as_ref()
    }

    pub fn is_due(&self) -> bool {
        self.is_due
    }
}

// A picture as a person just chose it, with the smaller copy that a model reads. It is theirs, so it is never printed.
pub struct ChosenPicture {
    id: PictureId,
    row: Json,
}

impl ChosenPicture {
    // None under an id that the AI service would refuse, and none of a copy that holds nothing.
    pub fn new(id: &str, media_type: &str, original: &[u8], model: &[u8]) -> Option<ChosenPicture> {
        let id = PictureId::new(id)?;
        if media_type.is_empty() || original.is_empty() || model.is_empty() {
            return None;
        }

        Some(ChosenPicture {
            id,
            row: PictureRow::row(media_type, original, model),
        })
    }

    pub fn id(&self) -> &str {
        self.id.as_str()
    }

    pub fn into_row(self) -> Json {
        self.row
    }
}

pub struct ReadTyped {
    chat: Chat,
}

impl ReadTyped {
    pub fn new(chat: Chat) -> ReadTyped {
        ReadTyped { chat }
    }

    fn field(self, store: &mut LentStore<'_, '_>) -> Result<ChatField, ReadError> {
        let mut reading = CoachReading::new(store)?;
        let kept = reading.chat_row(&self.chat)?;

        let picture = match kept.typed().and_then(ChatDraft::picture) {
            Some(picture) => reading.picture(picture)?,
            None => None,
        };
        let typed = kept.typed().cloned().map(|draft| TypedQuestion::new(draft, picture));
        Ok(ChatField::new(self.chat, typed, kept.is_due()))
    }
}

impl ReadingFunction for ReadTyped {
    type Answer = Result<Held<ChatField>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let field = self.field(store);

        ReadError::answered(field.map(|field| Held::new(binding, field)))
    }
}

// A picture that a message names, as the person chose it. None on every phone but the one that sent it.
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
