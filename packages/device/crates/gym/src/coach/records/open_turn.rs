use device_coach::asked::{ChatDraft, SentPicture};
use device_coach::changes::Changes;
use device_coach::picture::PictureRow;
use device_kit::draft::Draft;
use product_gym::coach::MessageState;
use product_gym::ids::{MessageId, ThreadId, WorkoutId};
use product_gym::reads::conversation::Conversation;
use product_gym::time::EpochMillis;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::queries::arguments::ScopeType;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::asked_question::{AskedQuestion, TurnIds};
use crate::coach::records::chat::Chat;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::end_turn::EndTurn;
use crate::coach::records::fail_turn::FailTurn;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::{ReadError, Unreadable};
use crate::records::{GymScope, HeldGym};
use crate::workout::held_workout::HeldWorkout;

// A picture that goes with a question, by its id, and the phone's row of it, none where that is gone.
#[derive(Clone)]
pub struct CarriedPicture {
    id: String,
    row: Option<Json>,
}

impl CarriedPicture {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn row(&self) -> Option<&Json> {
        self.row.as_ref()
    }
}

// The turns of a conversation that the next question is told of, oldest first.
#[derive(Clone)]
pub struct EarlierTurns(Vec<CoachMessage>);

impl EarlierTurns {
    pub fn new(messages: &[CoachMessage]) -> EarlierTurns {
        let said = messages.iter().map(CoachMessage::message).cloned().collect();
        let recent = Conversation::new(said).recent();
        let told = recent.iter().filter_map(|recent| {
            messages.iter().find(|message| message.message().id() == recent.id())
        });

        EarlierTurns(told.cloned().collect())
    }

    pub fn messages(&self) -> &[CoachMessage] {
        &self.0
    }

    // The model reads the words of the newest question again, so its pictures go along once more.
    pub fn pictures(&self) -> &[SentPicture] {
        let newest = self.0.iter().rfind(|message| !message.is_answer());
        newest.map(CoachMessage::pictures).unwrap_or_default()
    }
}

// What a turn was opened with, read as its records were written.
#[derive(Clone)]
pub struct OpenedRecords {
    ids: TurnIds,
    earlier: EarlierTurns,
    open_workout: Option<WorkoutId>,
    asked: ChatDraft,
    // This question's own and that of the newest one it is told of, in this order, so two at most: a question has one.
    pictures: Vec<CarriedPicture>,
}

impl OpenedRecords {
    pub fn ids(&self) -> &TurnIds {
        &self.ids
    }

    pub fn earlier(&self) -> &[CoachMessage] {
        self.earlier.messages()
    }

    pub fn open_workout(&self) -> Option<&WorkoutId> {
        self.open_workout.as_ref()
    }

    pub fn asked(&self) -> &ChatDraft {
        &self.asked
    }

    pub fn pictures(&self) -> &[CarriedPicture] {
        &self.pictures
    }
}

// Asks what stands in a chat's draft, which goes as the question is written. A turn the phone still marks is over with it, for one runs at a time.
#[derive(Clone)]
pub struct OpenTurn {
    chat: Chat,
}

impl OpenTurn {
    // The picture leaves the phone in this one form, whatever the person chose.
    const MEDIA_TYPE: &'static str = "image/jpeg";

    pub fn new(chat: Chat) -> OpenTurn {
        OpenTurn { chat }
    }

    // The opening, with the end of the turn that was left. One whose own end is refused fails, as any other.
    pub fn ending(opening: Draft, left: Option<&TurnMessage>, mark: &TurnMark) -> Draft {
        let running = left.and_then(|left| Some((left.id(), left.running().ok()?)));
        let opening = match running {
            Some((id, answer)) => {
                let end = EndTurn::new(id.clone(), MessageState::Interrupted).written(answer);
                opening.with(end.unwrap_or(FailTurn::new(id.clone()).written()))
            }
            None => opening,
        };

        match mark.round().is_some() || mark.has_stray_round() {
            true => opening.with_device_row(TurnMark::ROUND, None),
            false => opening,
        }
    }

    fn minted(
        desk: &mut WritingDesk<'_, '_>,
        type_name: &'static str,
    ) -> Result<Box<str>, ReadError> {
        let gym = GymScope::new()?;
        let of_type = ScopeType::new(desk.store().registry(), gym.scope().clone(), type_name)?;

        Ok(desk.mint_record_id(of_type)?.text().unwrap_or_default())
    }

    fn carried(
        reading: &mut CoachReading<'_, '_, '_>,
        picture: &str,
    ) -> Result<CarriedPicture, ReadError> {
        Ok(CarriedPicture {
            id: picture.to_owned(),
            row: reading.row(&PictureRow::key(picture))?,
        })
    }
}

impl CoachAct for OpenTurn {
    type Made = Result<OpenedRecords, RecordRefusal>;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let now = EpochMillis::new(desk.head().now());

        let mut reading = CoachReading::new(desk.store())?;
        if !reading.is_whole()? {
            return Ok(Decision::unchanged(Err(RecordRefusal::LogArriving)));
        }

        let messages = match self.chat.thread() {
            Some(thread) if reading.thread(thread)?.is_none() => {
                let refusal = RecordRefusal::GoneThread(thread.clone());
                return Ok(Decision::unchanged(Err(refusal)));
            }
            Some(thread) => reading.messages(thread)?,
            None => Vec::new(),
        };
        let typed = reading.chat_row(&self.chat)?;
        let asked = typed.typed().cloned().unwrap_or(ChatDraft::new(String::new(), None));

        let mut pictures = Vec::new();
        let mut sent = Vec::new();
        if let Some(picture) = asked.picture() {
            let carried = OpenTurn::carried(&mut reading, picture)?;
            let chosen = carried.row().and_then(|row| row.get("mediaType")).and_then(Json::as_str);
            let media_type = chosen.unwrap_or(OpenTurn::MEDIA_TYPE);
            sent.push(SentPicture::new(
                picture.to_owned(),
                media_type.to_owned(),
                true,
            ));
            pictures.push(carried);
        }
        let question = match AskedQuestion::new(asked.text().to_owned(), sent) {
            Ok(question) => question,
            Err(refusal) => return Ok(Decision::unchanged(Err(refusal))),
        };

        let earlier = EarlierTurns::new(&messages);
        for picture in earlier.pictures() {
            pictures.push(OpenTurn::carried(&mut reading, picture.id())?);
        }

        let mark = reading.mark()?;
        let left = match mark.message() {
            Some(message) => Some(reading.turn_message(message, &replica)?),
            None => None,
        };
        let open_workout = HeldWorkout::open(&HeldGym::read(desk.store())?, now)?;
        let open_workout = open_workout.map(|open| open.id().clone());

        let thread = match self.chat.thread() {
            Some(thread) => thread.clone(),
            None => {
                let minted = OpenTurn::minted(desk, GymScope::THREAD)?;
                ThreadId::new(&minted).map_err(|_| Unreadable::new(GymScope::THREAD, "id"))?
            }
        };
        let question_id = OpenTurn::minted(desk, GymScope::MESSAGE)?;
        let answer_id = OpenTurn::minted(desk, GymScope::MESSAGE)?;
        let message =
            |id: &str| MessageId::new(id).map_err(|_| Unreadable::new(GymScope::MESSAGE, "id"));
        let ids = TurnIds::new(thread, message(&question_id)?, message(&answer_id)?);

        let is_new = self.chat.thread().is_none();
        let opening = question.opening(&ids, is_new, &replica, now);
        let waiting = typed.with_typed(None).fields().map(ObjectBuilder::object);
        let draft = OpenTurn::ending(opening, left.as_ref(), &mark)
            .with_device_row(&self.chat.row_key(), waiting);
        let opened = OpenedRecords {
            ids,
            earlier,
            open_workout,
            asked,
            pictures,
        };
        Ok(Decision::new(Ok(opened), draft))
    }
}
