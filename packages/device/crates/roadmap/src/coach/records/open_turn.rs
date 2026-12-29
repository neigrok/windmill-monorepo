use device_coach::asked::{ChatDraft, SentPicture};
use device_kit::draft::{Draft, RecordWrite};
use device_kit::picture_row::PictureRow;
use product_roadmap::coach::{CoachMessage, MessageRole, MessageState};
use product_roadmap::errors::TextError;
use product_roadmap::ids::{MessageId, ReplicaId, StepId, ThreadId, TreeId};
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::coach::records::chat_drafts::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::RunningMark;
use crate::coach::setting::Setting;
use crate::coach::standing_reading::{Extent, StandingReading};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The records one turn writes: its conversation, the question and the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnIds {
    thread: ThreadId,
    person: MessageId,
    coach: MessageId,
}

impl TurnIds {
    pub fn new(thread: ThreadId, person: MessageId, coach: MessageId) -> TurnIds {
        TurnIds {
            thread,
            person,
            coach,
        }
    }

    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub fn person(&self) -> &MessageId {
        &self.person
    }

    pub fn coach(&self) -> &MessageId {
        &self.coach
    }
}

// A question with its pictures, held to its bounds, as a turn is opened with it.
pub struct AskedQuestion {
    text: String,
    pictures: Vec<SentPicture>,
    // What the phone is to keep of the pictures and does not yet, each under its key.
    kept: Vec<(String, Json)>,
}

impl AskedQuestion {
    pub const MAX_BYTES: usize = 8000;
    pub const MAX_PICTURES: usize = 1;
    // What a conversation is called that begins with a picture alone.
    const PICTURE_TITLE: &'static str = "Photo";

    pub fn new(
        text: String,
        pictures: Vec<SentPicture>,
        kept: Vec<(String, Json)>,
    ) -> Result<AskedQuestion, RecordRefusal> {
        if text.len() > AskedQuestion::MAX_BYTES {
            return Err(RecordRefusal::QuestionTooLong { bytes: text.len() });
        }
        if text.trim().is_empty() && pictures.is_empty() {
            return Err(RecordRefusal::BlankQuestion);
        }
        if text.contains('\0') {
            return Err(RecordRefusal::Title(TextError::Nul));
        }
        if pictures.len() > AskedQuestion::MAX_PICTURES {
            return Err(RecordRefusal::TooManyPictures);
        }

        Ok(AskedQuestion {
            text,
            pictures,
            kept,
        })
    }

    // The question, the answer that is about to begin and the phone's row of it, in one write, with the conversation where it is new.
    pub fn opening(
        &self,
        ids: &TurnIds,
        new_about: Option<&Chat>,
        replica: &ReplicaId,
        now: EpochMillis,
    ) -> Draft {
        let text = |text: &str| Json::String(text.into());
        let text_or_null = |said: Option<&str>| said.map_or(Json::Null, text);

        let mut draft = Draft::new();
        if let Some(chat) = new_about {
            let title = match self.text.trim().is_empty() {
                true => AskedQuestion::PICTURE_TITLE,
                false => &self.text,
            };
            let id = RecordId::named(ids.thread.as_str());
            let tree = chat.tree().map(TreeId::text);
            draft = draft.with(
                RecordWrite::create(DrawnRecord::THREAD, id)
                    .with_value("treeId", text_or_null(tree.as_deref()))
                    .with_value("stepId", text_or_null(chat.step().map(StepId::as_str)))
                    .with_value("title", text(title)),
            );
        }

        let message = |id: &MessageId, role: MessageRole, said: &str| {
            RecordWrite::create(DrawnRecord::MESSAGE, RecordId::named(id.as_str()))
                .with_value("threadId", text(ids.thread.as_str()))
                .with_value("role", text(role.name()))
                .with_value("text", text(said))
                .with_value("at", Json::Number(Number::count(now.millis())))
        };
        let question = message(&ids.person, MessageRole::Person, &self.text);
        let question = match self.pictures.is_empty() {
            true => question,
            false => {
                let pictures = self.pictures.iter().map(SentPicture::json);
                question.with_value("pictures", Json::Array(pictures.collect()))
            }
        };
        let answer = message(&ids.coach, MessageRole::Coach, "")
            .with_value("replica", text(replica.as_str()))
            .with_value("state", text(MessageState::Running.name()))
            .with_value("truncated", Json::Bool(false))
            .with_value("refusal", Json::Null);
        draft = draft.with(question).with(answer);

        let kept = self.pictures.iter().filter(|picture| picture.is_local_only());
        for key in kept.map(|picture| PictureRow::key(picture.id())) {
            if let Some((_, row)) = self.kept.iter().find(|(kept, _)| *kept == key) {
                draft = draft.with_device_row(&key, Some(row.clone()));
            }
        }
        let mark = RunningMark::new(ids.coach.clone());
        draft.with_device_row(&RunningMark::key(&ids.coach), Some(mark.row()))
    }
}

// What a turn was opened with, read as its records were written.
#[derive(Clone)]
pub struct OpenedRecords {
    ids: TurnIds,
    // What the conversation is about, which its first question said.
    about: Chat,
    earlier: Vec<CoachMessage>,
    // None of a conversation about every roadmap.
    setting: Option<Json>,
    asked: ChatDraft,
    // The phone's row of the picture, none where that is gone.
    picture: Option<Json>,
}

impl OpenedRecords {
    pub fn ids(&self) -> &TurnIds {
        &self.ids
    }

    pub fn about(&self) -> &Chat {
        &self.about
    }

    pub fn earlier(&self) -> &[CoachMessage] {
        &self.earlier
    }

    pub fn setting(&self) -> Option<&Json> {
        self.setting.as_ref()
    }

    pub fn asked(&self) -> &ChatDraft {
        &self.asked
    }

    pub fn picture(&self) -> Option<&Json> {
        self.picture.as_ref()
    }
}

// Asks what stands in a chat's draft, which goes as the question is written.
#[derive(Clone)]
pub struct OpenTurn {
    chat: Chat,
    thread: Option<ThreadId>,
}

impl OpenTurn {
    // The picture leaves the phone in this one form, whatever the person chose.
    const MEDIA_TYPE: &'static str = "image/jpeg";

    pub fn new(chat: Chat, thread: Option<ThreadId>) -> OpenTurn {
        OpenTurn { chat, thread }
    }
}

impl RoadmapAct for OpenTurn {
    type Made = Result<OpenedRecords, RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut roadmaps = RoadmapReading::new(desk.store())?;
        let mut reading = CoachReading::new(&mut roadmaps);
        let (about, earlier) = match &self.thread {
            None => (self.chat.clone(), Vec::new()),
            Some(thread) => {
                let Some(conversation) = reading.conversation(thread)? else {
                    let refusal = RecordRefusal::GoneThread(thread.clone());
                    return Ok(Decision::new(Err(refusal), None));
                };
                let about = conversation.thread();
                let about = Chat::new(about.tree(), about.step().cloned());
                (about, conversation.messages().to_vec())
            }
        };
        let drafts = reading.drafts(&self.chat)?;
        let asked = drafts.draft(self.chat.step());
        let asked = asked.unwrap_or(ChatDraft::new(String::new(), None));
        let picture = match asked.picture() {
            Some(picture) => reading.row(&PictureRow::key(picture))?,
            None => None,
        };

        let chosen = picture.as_ref().and_then(|row| row.get("mediaType")).and_then(Json::as_str);
        let media_type = chosen.unwrap_or(OpenTurn::MEDIA_TYPE);
        let pictures = asked
            .picture()
            .map(|picture| SentPicture::new(picture.to_owned(), media_type.to_owned(), true));
        let question = asked.text().to_owned();
        let question = AskedQuestion::new(question, pictures.into_iter().collect(), Vec::new());
        let question = match question {
            Ok(question) => question,
            Err(refusal) => return Ok(Decision::new(Err(refusal), None)),
        };

        let setting = match about.tree() {
            Some(tree) => {
                let standing =
                    StandingReading::new(Extent::Around(tree)).standing(&mut roadmaps)?;
                Setting::new(Some(tree), about.step().cloned()).json(&standing)
            }
            None => None,
        };

        let message = IdMint::new(RoadmapScope::Account, DrawnRecord::MESSAGE);
        let thread = match &self.thread {
            Some(thread) => thread.clone(),
            None => {
                let mint = IdMint::new(RoadmapScope::Account, DrawnRecord::THREAD);
                mint.id(desk, |id| ThreadId::new(id).ok())?
            }
        };
        let person = message.id(desk, |id| MessageId::new(id).ok())?;
        let coach = message.id(desk, |id| MessageId::new(id).ok())?;
        let ids = TurnIds::new(thread, person, coach);

        let replica = ReplicaId::new(desk.head().replica().as_str());
        let now = EpochMillis::new(desk.head().now());
        let new_about = self.thread.is_none().then_some(&self.chat);
        let left = drafts.with_draft(self.chat.step(), None);
        let draft = question
            .opening(&ids, new_about, &replica, now)
            .with_device_row(&self.chat.row_key(), left.row());
        let opened = OpenedRecords {
            ids,
            about,
            earlier,
            setting,
            asked,
            picture,
        };
        Ok(Decision::new(
            Ok(opened),
            Some((RoadmapScope::Account, draft)),
        ))
    }
}
