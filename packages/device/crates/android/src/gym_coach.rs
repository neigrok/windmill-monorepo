use std::sync::Arc;

use device_account::account_call::{AccountCall, Secret};
use device_app::turn::Turn;
use device_coach::asked::ChatField;
use device_coach::end::AnswerStanding;
use device_coach::picture::{ChosenPicture, PictureBytes, TypedPicture};
use device_gym::coach::ability::GymAbility;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::coach_message::CoachMessage;
use device_gym::coach::room::answer_reading::{ReadLine, ReadStep, StepDetail};
use device_gym::coach::room::conversation::{RoomAnswer, RoomConversation, RoomMessage};
use device_gym::coach::room::conversation_list::{ComesTo, ConversationList, ConversationRow};
use device_gym::coach::room::room_records::Made;
use device_kit::acts::Held;
use product_gym::coach::Message;
use product_gym::ids::{MessageId, ThreadId};

use crate::account_doors::AccountDoorCall;
use crate::coach_turn::BegunCoachOut;
use crate::device::Device;
use crate::gym::{GymAnswerOut, MovementOut, RoutineOut};
use crate::gym_proposals::ProposalOut;
use crate::notes::NoteOut;
use crate::turn::{FailureOut, TurnOut};
use crate::workout::EpochOut;

// The most bytes a question may have, for a field to say before it is sent.
#[uniffi::export]
pub fn max_question_bytes() -> u32 {
    Message::MAX_QUESTION_BYTES as u32
}

// Coach's room in the gym.
#[uniffi::export]
impl Device {
    // None for what is no conversation's id.
    pub fn gym_conversation(&self, thread: String) -> GymConversationReadOut {
        let (conversation, turn) = match ThreadId::new(&thread) {
            Ok(thread) => self.0.gym_conversation(thread),
            Err(_) => (None, Turn::default()),
        };

        GymConversationReadOut {
            conversation: conversation.map(|held| Arc::new(HeldGymConversation(held))),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn gym_conversations(&self) -> GymConversationsReadOut {
        let (conversations, turn) = self.0.gym_conversations();

        GymConversationsReadOut {
            conversations: conversations.map(|held| Arc::new(HeldGymConversations(held))),
            turn: TurnOut::from(&turn),
        }
    }

    // What Coach proposed in it stays.
    pub fn delete_gym_conversation(
        &self,
        conversations: Arc<HeldGymConversations>,
        thread: String,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.delete_conversation", || {
            let thread = ThreadId::new(&thread).ok()?;

            Some(self.0.delete_gym_conversation(&conversations.0, thread))
        })
    }

    // The field of a conversation, or of the one that its question will begin, where none is named.
    pub fn gym_question(&self, thread: Option<String>) -> GymQuestionReadOut {
        let chat = match thread.as_deref().map(ThreadId::new) {
            None => Some(Chat::New),
            Some(Ok(thread)) => Some(Chat::In(thread)),
            Some(Err(_)) => None,
        };
        let (question, turn) = match chat {
            Some(chat) => self.0.gym_question(chat),
            None => (None, Turn::default()),
        };

        GymQuestionReadOut {
            question: question.map(|held| Arc::new(HeldGymQuestion(held))),
            turn: TurnOut::from(&turn),
        }
    }

    // What is typed and chosen by now, in the place of all that the field held. Nothing typed and no picture empties it.
    pub fn keep_gym_question(
        &self,
        question: Arc<HeldGymQuestion>,
        text: String,
        picture: Option<QuestionPictureIn>,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.keep_question", || {
            let picture = match picture {
                Some(picture) => Some(picture.typed()?),
                None => None,
            };

            Some(self.0.keep_gym_question(&question.0, text, picture))
        })
    }

    // Sends what stands in a field, for an account or for whoever uses the phone without one. Nothing is begun while another turn runs, or before what an earlier process left was taken up.
    pub fn ask_gym_coach(
        &self,
        question: Arc<HeldGymQuestion>,
        account: Option<String>,
    ) -> BegunCoachOut {
        BegunCoachOut::seated(account, |seat| self.0.ask_gym_coach(&question.0, seat))
    }

    // Goes on with what an earlier process left running, and asks for it once for each person.
    pub fn take_up_gym_coach(&self, account: Option<String>) -> BegunCoachOut {
        BegunCoachOut::seated(account, |seat| self.0.take_up_gym_coach(seat))
    }

    pub fn gym_sent_picture(&self, picture: String) -> SentPictureReadOut {
        let (sent, turn) = self.0.gym_sent_picture(&picture);

        let state = match sent {
            Some(Some(picture)) => SentPictureOut::Here {
                bytes: picture.bytes().to_vec(),
            },
            Some(None) => SentPictureOut::Elsewhere,
            None => SentPictureOut::NotRead,
        };
        SentPictureReadOut {
            picture: state,
            turn: TurnOut::from(&turn),
        }
    }

    pub fn gym_setup(&self) -> GymSetupReadOut {
        let (setup, turn) = self.0.gym_setup();

        GymSetupReadOut {
            setup: setup.map(|held| Arc::new(HeldGymSetup(held))),
            turn: TurnOut::from(&turn),
        }
    }

    // The person answered Coach's first words, or sent them away.
    pub fn keep_gym_setup_answered(&self, setup: Arc<HeldGymSetup>) -> TurnOut {
        TurnOut::from(&self.0.keep_gym_setup_answered(&setup.0))
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymConversationRead")]
pub struct GymConversationReadOut {
    // None where it could not be read. One that is not here is read, and has no title.
    pub conversation: Option<Arc<HeldGymConversation>>,
    pub turn: TurnOut,
}

// A conversation at one moment, in the order it was said, of which a screen takes the messages in view.
#[derive(uniffi::Object)]
pub struct HeldGymConversation(Held<RoomConversation>);

#[uniffi::export]
impl HeldGymConversation {
    // Whether all of the gym is here. Until it is, nobody can say that the conversation, or a proposal made in it, is gone.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.conversation_is_whole", || self.0.shown().is_whole())
    }

    // None where the conversation is not here.
    pub fn title(&self) -> Result<Option<String>, FailureOut> {
        FailureOut::or_read("gym.conversation_title", || {
            self.0.shown().thread().map(|thread| thread.title().to_owned())
        })
    }

    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("gym.message_count", || self.0.shown().count() as u32)
    }

    // Where a message stands, counted from none.
    pub fn place(&self, message: String) -> Result<Option<u32>, FailureOut> {
        FailureOut::or_read("gym.message_place", || {
            let message = MessageId::new(&message).ok()?;

            self.0.shown().place(&message).map(|place| place as u32)
        })
    }

    // What there is of the messages asked for, or none where one of them cannot be read.
    pub fn window(&self, first: u32, count: u32) -> Result<Option<Vec<GymMessageOut>>, FailureOut> {
        FailureOut::or_read("gym.messages", || {
            let messages = self.0.shown().window(first as usize, count as usize).ok()?;

            Some(messages.iter().map(GymMessageOut::from).collect())
        })
    }

    // What Coach read for an answer, call by call. None where there is no such answer, or it cannot be read.
    pub fn steps(&self, answer: String) -> Result<Option<Vec<GymReadStepOut>>, FailureOut> {
        FailureOut::or_read("gym.read_steps", || {
            let answer = MessageId::new(&answer).ok()?;
            let steps = self.0.shown().steps(&answer).ok()??;

            Some(steps.iter().map(GymReadStepOut::from).collect())
        })
    }

    // The call that reports an answer, with its question and what the person adds. None where there is no such answer.
    pub fn report(
        &self,
        answer: String,
        words: String,
    ) -> Result<Option<Arc<AccountDoorCall>>, FailureOut> {
        FailureOut::or_read("gym.report_answer", || {
            let answer = MessageId::new(&answer).ok()?;
            let report = self.0.shown().report(&answer, &words)?;
            let call = AccountCall::ReportAnswer(Secret::new(&report.text()));

            Some(Arc::new(AccountDoorCall::new(call)))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymMessage")]
pub enum GymMessageOut {
    Question {
        id: String,
        text: String,
        // By their ids, under which this phone may hold them.
        pictures: Vec<String>,
        at_ms: i64,
    },
    Answer {
        id: String,
        text: String,
        at_ms: i64,
        standing: GymAnswerStanding,
        // None while it is being written, and where it neither read nor made anything.
        read: Option<GymReadLine>,
        // The proposals first, for they wait on the person.
        made: Vec<GymMadeOut>,
        // Whether Coach was refused a call that only a person who is signed in may have.
        needs_account: bool,
    },
}

impl From<&RoomMessage<'_>> for GymMessageOut {
    fn from(message: &RoomMessage<'_>) -> Self {
        match message {
            RoomMessage::Question(question) => GymMessageOut::from(*question),
            RoomMessage::Answer(answer) => GymMessageOut::from(answer),
        }
    }
}

impl From<&CoachMessage> for GymMessageOut {
    fn from(question: &CoachMessage) -> Self {
        let message = question.message();
        let pictures = question.pictures().iter();

        GymMessageOut::Question {
            id: message.id().as_str().to_owned(),
            text: message.text().to_owned(),
            pictures: pictures.map(|picture| picture.id().to_owned()).collect(),
            at_ms: EpochOut::millis(message.at()),
        }
    }
}

impl From<&RoomAnswer<'_>> for GymMessageOut {
    fn from(answer: &RoomAnswer<'_>) -> Self {
        let message = answer.message().message();

        GymMessageOut::Answer {
            id: message.id().as_str().to_owned(),
            text: message.text().to_owned(),
            at_ms: EpochOut::millis(message.at()),
            standing: GymAnswerStanding::from(answer.standing()),
            read: answer.read().map(GymReadLine::from),
            made: answer.made().iter().map(GymMadeOut::from).collect(),
            needs_account: answer.needs_account(),
        }
    }
}

// Where an answer stands with the person who waits for it.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymAnswerStanding {
    // This phone's turn is not over. What it did last is none until a call has run.
    Working { latest: Option<CoachAbility> },
    WorkingElsewhere,
    Whole,
    // It ended before all was said.
    CutShort,
    Declined,
    Failed,
    Stopped,
    Interrupted,
}

impl From<AnswerStanding<GymAbility>> for GymAnswerStanding {
    fn from(standing: AnswerStanding<GymAbility>) -> Self {
        match standing {
            AnswerStanding::Working(latest) => GymAnswerStanding::Working {
                latest: latest.map(CoachAbility::from),
            },
            AnswerStanding::WorkingElsewhere => GymAnswerStanding::WorkingElsewhere,
            AnswerStanding::Whole => GymAnswerStanding::Whole,
            AnswerStanding::CutShort => GymAnswerStanding::CutShort,
            AnswerStanding::Declined => GymAnswerStanding::Declined,
            AnswerStanding::Failed => GymAnswerStanding::Failed,
            AnswerStanding::Stopped => GymAnswerStanding::Stopped,
            AnswerStanding::Interrupted => GymAnswerStanding::Interrupted,
        }
    }
}

// What Coach may read and do in the gym.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymAbility")]
pub enum CoachAbility {
    ListRoutines,
    ListExercises,
    ListSessions,
    GetSession,
    GetSessions,
    LastTime,
    GetLastTimes,
    GetStats,
    ListNotes,
    ListBodyweight,
    CreateRoutine,
    CreateExercise,
    SaveNote,
    EditNote,
    DeleteNote,
    ProposeRoutineChange,
    ProposeRoutineRemoval,
    ProposeWorkoutChange,
}

impl From<GymAbility> for CoachAbility {
    fn from(ability: GymAbility) -> Self {
        match ability {
            GymAbility::ListRoutines => CoachAbility::ListRoutines,
            GymAbility::ListExercises => CoachAbility::ListExercises,
            GymAbility::ListSessions => CoachAbility::ListSessions,
            GymAbility::GetSession => CoachAbility::GetSession,
            GymAbility::GetSessions => CoachAbility::GetSessions,
            GymAbility::LastTime => CoachAbility::LastTime,
            GymAbility::GetLastTimes => CoachAbility::GetLastTimes,
            GymAbility::GetStats => CoachAbility::GetStats,
            GymAbility::ListNotes => CoachAbility::ListNotes,
            GymAbility::ListBodyweight => CoachAbility::ListBodyweight,
            GymAbility::CreateRoutine => CoachAbility::CreateRoutine,
            GymAbility::CreateExercise => CoachAbility::CreateExercise,
            GymAbility::SaveNote => CoachAbility::SaveNote,
            GymAbility::EditNote => CoachAbility::EditNote,
            GymAbility::DeleteNote => CoachAbility::DeleteNote,
            GymAbility::ProposeRoutineChange => CoachAbility::ProposeRoutineChange,
            GymAbility::ProposeRoutineRemoval => CoachAbility::ProposeRoutineRemoval,
            GymAbility::ProposeWorkoutChange => CoachAbility::ProposeWorkoutChange,
        }
    }
}

// What an answer rests on, in one line.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymReadLine {
    // Each once, however many calls read it.
    Workouts { count: u32, weeks: u32 },
    MovementHistory,
    // It made something and looked at nothing first.
    Nothing,
}

impl From<ReadLine> for GymReadLine {
    fn from(line: ReadLine) -> Self {
        match line {
            ReadLine::Workouts { count, weeks } => GymReadLine::Workouts { count, weeks },
            ReadLine::MovementHistory => GymReadLine::MovementHistory,
            ReadLine::Nothing => GymReadLine::Nothing,
        }
    }
}

// Something Coach made that still stands, as it stands now.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "GymMade")]
pub enum GymMadeOut {
    Routine { routine: RoutineOut },
    Movement { movement: MovementOut },
    Note { note: NoteOut },
    Proposal { proposal: ProposalOut },
    // It was made, and is there no more.
    GoneProposal,
}

impl From<&Made> for GymMadeOut {
    fn from(made: &Made) -> Self {
        match made {
            Made::Routine(routine) => GymMadeOut::Routine {
                routine: RoutineOut::from(routine),
            },
            Made::Movement(movement) => GymMadeOut::Movement {
                movement: MovementOut::from(movement),
            },
            Made::Note(note) => GymMadeOut::Note {
                note: NoteOut::from(note),
            },
            Made::Proposal(card) => GymMadeOut::Proposal {
                proposal: ProposalOut::from(card.as_ref()),
            },
            Made::GoneProposal => GymMadeOut::GoneProposal,
        }
    }
}

// One call of an answer's that ran.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "GymReadStep")]
pub struct GymReadStepOut {
    pub ability: CoachAbility,
    pub detail: GymStepDetail,
}

impl From<&ReadStep> for GymReadStepOut {
    fn from(step: &ReadStep) -> Self {
        GymReadStepOut {
            ability: CoachAbility::from(step.ability()),
            detail: GymStepDetail::from(step.detail()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum GymStepDetail {
    Workouts {
        count: u32,
        weeks: u32,
        // When the first and the last of those that are still there began, none where all are gone.
        first_began_ms: Option<i64>,
        last_began_ms: Option<i64>,
    },
    // How many there are now.
    Notes {
        count: u32,
    },
    // By the names they have now.
    Routines {
        names: Vec<String>,
    },
    Made {
        made: Vec<GymMadeOut>,
    },
    Nothing,
}

impl From<&StepDetail> for GymStepDetail {
    fn from(detail: &StepDetail) -> Self {
        match detail {
            StepDetail::Workouts {
                count,
                weeks,
                began,
            } => GymStepDetail::Workouts {
                count: *count,
                weeks: *weeks,
                first_began_ms: began.map(|(first, _)| EpochOut::millis(first)),
                last_began_ms: began.map(|(_, last)| EpochOut::millis(last)),
            },
            StepDetail::Notes(count) => GymStepDetail::Notes {
                count: *count as u32,
            },
            StepDetail::Routines(names) => GymStepDetail::Routines {
                names: names.iter().map(|name| name.as_str().to_owned()).collect(),
            },
            StepDetail::Made(made) => GymStepDetail::Made {
                made: made.iter().map(GymMadeOut::from).collect(),
            },
            StepDetail::Nothing => GymStepDetail::Nothing,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymConversationsRead")]
pub struct GymConversationsReadOut {
    // None where they could not be read.
    pub conversations: Option<Arc<HeldGymConversations>>,
    pub turn: TurnOut,
}

// The conversations at one moment, the last one spoken in first, of which a screen takes the rows in view.
#[derive(uniffi::Object)]
pub struct HeldGymConversations(Held<ConversationList>);

#[uniffi::export]
impl HeldGymConversations {
    // Whether every conversation is here. Until it is, nobody can say that there is none.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.conversations_are_whole", || self.0.shown().is_whole())
    }

    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("gym.conversation_count", || self.0.shown().count() as u32)
    }

    // Where a conversation stands, counted from none.
    pub fn place(&self, thread: String) -> Result<Option<u32>, FailureOut> {
        FailureOut::or_read("gym.conversation_place", || {
            let thread = ThreadId::new(&thread).ok()?;

            self.0.shown().place(&thread).map(|place| place as u32)
        })
    }

    // Whether something is typed or chosen for a conversation that has not begun.
    pub fn has_unsent(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.has_unsent", || self.0.shown().unsent().is_some())
    }

    // What there is of the rows asked for, or none where one of them cannot be read.
    pub fn window(
        &self,
        first: u32,
        count: u32,
    ) -> Result<Option<Vec<GymConversationRowOut>>, FailureOut> {
        FailureOut::or_read("gym.conversation_rows", || {
            let rows = self.0.shown().window(first as usize, count as usize).ok()?;

            Some(rows.iter().map(GymConversationRowOut::from).collect())
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "GymConversationRow")]
pub struct GymConversationRowOut {
    pub thread: String,
    pub title: String,
    // None where nothing was said in it yet.
    pub last_said_at_ms: Option<i64>,
    pub comes_to: GymComesTo,
}

impl From<&ConversationRow> for GymConversationRowOut {
    fn from(row: &ConversationRow) -> Self {
        GymConversationRowOut {
            thread: row.thread().id().as_str().to_owned(),
            title: row.thread().title().to_owned(),
            last_said_at_ms: row.last_said_at().map(EpochOut::millis),
            comes_to: GymComesTo::from(row.comes_to()),
        }
    }
}

// What a conversation came to, by the first of these that holds.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[expect(
    clippy::large_enum_variant,
    reason = "each is written over to Kotlin at once and never kept"
)]
pub enum GymComesTo {
    Answering,
    // Its last answer was cut off or failed.
    Interrupted,
    Stopped,
    // Something is typed there and not sent.
    Draft,
    Proposal { proposal: ProposalOut },
    // How many Coach made that still stand.
    Routines { count: u32 },
    Words,
}

impl From<&ComesTo> for GymComesTo {
    fn from(comes_to: &ComesTo) -> Self {
        match comes_to {
            ComesTo::Answering => GymComesTo::Answering,
            ComesTo::Interrupted => GymComesTo::Interrupted,
            ComesTo::Stopped => GymComesTo::Stopped,
            ComesTo::Draft => GymComesTo::Draft,
            ComesTo::Proposal(card) => GymComesTo::Proposal {
                proposal: ProposalOut::from(card.as_ref()),
            },
            ComesTo::Routines(count) => GymComesTo::Routines {
                count: *count as u32,
            },
            ComesTo::Words => GymComesTo::Words,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymQuestionRead")]
pub struct GymQuestionReadOut {
    // None where the field could not be read, and none for what is no conversation's id.
    pub question: Option<Arc<HeldGymQuestion>>,
    pub turn: TurnOut,
}

// The field of a chat as it stood when it was opened. What is typed since is kept over it, so it goes to nobody else.
#[derive(uniffi::Object)]
pub struct HeldGymQuestion(Held<ChatField<Chat>>);

#[uniffi::export]
impl HeldGymQuestion {
    // Empty where nothing is typed.
    pub fn text(&self) -> Result<String, FailureOut> {
        FailureOut::or_read("gym.question_text", || {
            let typed = self.0.shown().typed();

            typed.map(|typed| typed.draft().text().to_owned()).unwrap_or_default()
        })
    }

    pub fn picture(&self) -> Result<Option<KeptPictureOut>, FailureOut> {
        FailureOut::or_read("gym.question_picture", || {
            let typed = self.0.shown().typed()?;

            Some(KeptPictureOut {
                id: typed.draft().picture()?.to_owned(),
                bytes: typed.picture().map(PictureBytes::bytes).map(<[u8]>::to_vec),
            })
        })
    }
}

// The picture beside a question that is not sent. It is the person's, so it is never printed.
#[derive(PartialEq, uniffi::Record)]
#[uniffi(name = "KeptPicture")]
pub struct KeptPictureOut {
    pub id: String,
    // As the person chose it. None where this phone has it no more.
    pub bytes: Option<Vec<u8>>,
}

// The picture that stands beside a question as it is kept.
#[derive(uniffi::Enum)]
#[uniffi(name = "QuestionPicture")]
pub enum QuestionPictureIn {
    // The one that was kept before, by its id.
    Kept {
        id: String,
    },
    // One just chosen, under an id of 22 to 64 letters, digits, - and _, which a random UUID is. The model reads the smaller copy, a JPEG.
    Chosen {
        id: String,
        media_type: String,
        original: Vec<u8>,
        model: Vec<u8>,
    },
}

impl QuestionPictureIn {
    fn typed(self) -> Option<TypedPicture> {
        Some(match self {
            QuestionPictureIn::Kept { id } => TypedPicture::Kept(id),
            QuestionPictureIn::Chosen {
                id,
                media_type,
                original,
                model,
            } => TypedPicture::Chosen(ChosenPicture::new(&id, &media_type, original, model)?),
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "SentPictureRead")]
pub struct SentPictureReadOut {
    pub picture: SentPictureOut,
    pub turn: TurnOut,
}

// A picture of a message. It is the person's, so it is never printed.
#[derive(PartialEq, uniffi::Enum)]
#[uniffi(name = "SentPicture")]
pub enum SentPictureOut {
    // As the person chose it.
    Here { bytes: Vec<u8> },
    // Its bytes stay on the phone that sent it.
    Elsewhere,
    NotRead,
}

#[derive(uniffi::Record)]
#[uniffi(name = "GymSetupRead")]
pub struct GymSetupReadOut {
    // None where the gym could not be read.
    pub setup: Option<Arc<HeldGymSetup>>,
    pub turn: TurnOut,
}

// Whether Coach speaks first in a gym that nobody has used yet.
#[derive(uniffi::Object)]
pub struct HeldGymSetup(Held<bool>);

#[uniffi::export]
impl HeldGymSetup {
    pub fn is_offered(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.setup_is_offered", || *self.0.shown())
    }
}

#[cfg(test)]
mod tests {
    use device_kit::draft::{Draft, RecordWrite};
    use product_gym::time::EpochMillis;
    use sync_core::id::RecordId;
    use sync_core::json::Json;

    use super::*;
    use crate::gym::GymEndOut;
    use crate::testing::Folder;

    // Three conversations, one said in after the other, as another phone of the account left them.
    fn talks() -> Draft {
        let text = |text: &str| Json::String(text.into());
        let talks = ["big-talk", "small-talk", "last-talk"].into_iter().zip([1000, 2000, 3000]);

        talks.fold(Draft::new(), |draft, (thread, at)| {
            let begun = RecordWrite::create("thread", RecordId::named(thread))
                .with_value("title", text(thread));
            let said = RecordWrite::create("message", RecordId::named(&format!("{thread}-said")))
                .with_value("threadId", text(thread))
                .with_value("role", text("lifter"))
                .with_value("at", Json::parse(format!("{at}").as_bytes()).unwrap())
                .with_value("text", text("Big task?"));
            draft.with(begun).with(said)
        })
    }

    #[test]
    fn a_window_of_the_conversations_is_what_there_is_of_it_and_each_knows_its_place() {
        let folder = Folder::new("windows");
        folder.plant(talks());
        let list = folder.device().gym_conversations().conversations.unwrap();
        let titles = |first: u32, count: u32| -> Vec<String> {
            let rows = list.window(first, count).unwrap().unwrap();
            rows.into_iter().map(|row| row.title).collect()
        };

        assert_eq!(list.count().unwrap(), 3);
        assert_eq!(titles(0, 2), ["last-talk", "small-talk"]);
        assert_eq!(titles(2, 2), ["big-talk"]);
        assert_eq!(titles(3, 2), Vec::<String>::new());
        assert_eq!(titles(u32::MAX, u32::MAX), Vec::<String>::new());
        let places = ["big-talk", "gone-talk", ""].map(|id| list.place(id.to_owned()).unwrap());
        assert_eq!(places, [Some(2), None, None]);
    }

    #[test]
    fn a_conversation_crosses_with_its_messages_and_one_that_is_gone_is_read_without_a_title() {
        let folder = Folder::new("conversation");
        folder.plant(talks());
        let device = folder.device();
        let talk = |id: &str| device.gym_conversation(id.to_owned()).conversation.unwrap();

        let big = talk("big-talk");
        assert_eq!(big.title().unwrap(), Some("big-talk".to_owned()));
        assert_eq!(big.place("big-talk-said".to_owned()).unwrap(), Some(0));
        assert_eq!(
            big.window(0, 5).unwrap(),
            Some(vec![GymMessageOut::Question {
                id: "big-talk-said".to_owned(),
                text: "Big task?".to_owned(),
                at_ms: 1000,
                pictures: vec![],
            }])
        );

        let gone = talk("gone-talk");
        assert_eq!(gone.title().unwrap(), None);
        assert_eq!(gone.window(0, 5).unwrap(), Some(vec![]));
    }

    #[test]
    fn each_list_of_coachs_room_says_whether_all_of_it_is_here() {
        let folder = Folder::new("arriving");
        let told = || {
            let device = folder.device();
            let talk = device.gym_conversation("big-talk".to_owned()).conversation.unwrap();
            let talks = device.gym_conversations().conversations.unwrap();
            let proposals = device.gym_proposals().proposals.unwrap();
            let notes = device.notes().notes.unwrap();

            [
                talk.is_whole().unwrap(),
                talks.is_whole().unwrap(),
                proposals.is_whole().unwrap(),
                notes.is_whole().unwrap(),
                device.gym_setup().setup.unwrap().is_offered().unwrap(),
            ]
        };
        assert_eq!(told(), [true; 5]);

        folder.sign_in();
        assert_eq!(told(), [false; 5]);
    }

    #[test]
    fn what_is_no_id_reads_nothing_and_writes_nothing() {
        let folder = Folder::new("ids");
        let device = folder.device();
        assert!(device.gym_conversation(String::new()).conversation.is_none());
        assert!(device.gym_question(Some(String::new())).question.is_none());

        let list = device.gym_conversations().conversations.unwrap();
        let deleted = device.delete_gym_conversation(list, String::new());
        assert_eq!(deleted.end, GymEndOut::NotWritten);

        let field = device.gym_question(None).question.unwrap();
        let short = QuestionPictureIn::Chosen {
            id: "too-short".to_owned(),
            media_type: "image/png".to_owned(),
            original: vec![1],
            model: vec![1],
        };
        let kept = device.keep_gym_question(field, "Big task?".to_owned(), Some(short));
        assert_eq!(kept.end, GymEndOut::NotWritten);
        let field = device.gym_question(None).question.unwrap();
        assert_eq!(field.text().unwrap(), "");
        let sent = device.gym_sent_picture("too-short".to_owned()).picture;
        assert!(matches!(sent, SentPictureOut::Elsewhere));
    }

    #[test]
    fn what_a_call_read_and_did_keeps_its_name_and_its_order() {
        let detail = GymStepDetail::from(&StepDetail::Workouts {
            count: 3,
            weeks: 2,
            began: Some((EpochMillis::new(1000), EpochMillis::new(2000))),
        });
        let expected = GymStepDetail::Workouts {
            count: 3,
            weeks: 2,
            first_began_ms: Some(1000),
            last_began_ms: Some(2000),
        };
        assert_eq!(detail, expected);

        for ability in GymAbility::all() {
            let told = CoachAbility::from(ability);
            assert_eq!(format!("{told:?}"), format!("{ability:?}"));
        }
    }
}
