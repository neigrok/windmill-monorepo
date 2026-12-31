use std::sync::Arc;

use device_account::account_call::AccountCall;
use device_app::turn::Turn;
use device_coach::asked::ChatField;
use device_coach::end::AnswerStanding;
use device_kit::acts::Held;
use device_kit::service_call::Secret;
use device_roadmap::coach::ability::{ReadAbility, RoadmapAbility, WriteAbility};
use device_roadmap::coach::records::chat_drafts::Chat;
use device_roadmap::coach::records::history::MadeProposal;
use device_roadmap::coach::records::open_turn::AskedQuestion;
use device_roadmap::coach::records::recorded::ReceiptChange;
use device_roadmap::coach::room::answer_reading::{ReadLine, ReadRow};
use device_roadmap::coach::room::conversation::{
    RoomAnswer, RoomConversation, RoomMessage, RoomQuestion, RoomReceipt,
};
use device_roadmap::coach::room::conversation_list::{ConversationList, ListedConversation};
use device_roadmap::coach::room::names::Subject;
use device_roadmap::coach::standing_roadmap::StepField;
use device_roadmap::coach::step_form::FormField;
use product_roadmap::ids::{MessageId, StepId, ThreadId, TreeId};
use product_roadmap::time::EpochMillis;

use crate::coach_pictures::{KeptPictureOut, QuestionPictureIn, SentPictureReadOut};
use crate::coach_turn::BegunCoachOut;
use crate::device::Device;
use crate::door_call::DoorCall;
use crate::roadmap::RoadmapAnswerOut;
use crate::roadmap_proposals::{RoadmapProposalCardOut, RoadmapProposalState};
use crate::turn::{FailureOut, TurnOut};

// The most bytes a question about roadmaps may have, for a field to say before it is sent.
#[uniffi::export]
pub fn max_roadmap_question_bytes() -> u32 {
    AskedQuestion::MAX_BYTES as u32
}

// Coach's room in the roadmaps.
#[uniffi::export]
impl Device {
    // None for what is no conversation's id.
    pub fn roadmap_conversation(&self, thread: String) -> RoadmapConversationReadOut {
        let (conversation, turn) = match ThreadId::new(&thread) {
            Ok(thread) => self.0.roadmap_conversation(thread),
            Err(_) => (None, Turn::default()),
        };

        RoadmapConversationReadOut {
            conversation: conversation.map(|held| Arc::new(HeldRoadmapConversation(held))),
            turn: TurnOut::from(&turn),
        }
    }

    // Every conversation, those about the roadmap that is open first, or those about one roadmap alone.
    pub fn roadmap_conversations(
        &self,
        current: Option<String>,
        only: Option<String>,
    ) -> RoadmapConversationsReadOut {
        let current = current.and_then(|id| TreeId::new(&id).ok());
        let (conversations, turn) = match only.as_deref().map(TreeId::new).transpose() {
            Ok(only) => self.0.roadmap_conversations(current, only),
            Err(_) => (None, Turn::default()),
        };

        RoadmapConversationsReadOut {
            conversations: conversations.map(|held| Arc::new(HeldRoadmapConversations(held))),
            turn: TurnOut::from(&turn),
        }
    }

    // What Coach proposed in it goes with it.
    pub fn delete_roadmap_conversation(
        &self,
        conversations: Arc<HeldRoadmapConversations>,
        thread: String,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.delete_conversation", || {
            let thread = ThreadId::new(&thread).ok()?;

            Some(self.0.delete_roadmap_conversation(&conversations.0, thread))
        })
    }

    // The field of a chat: about a roadmap and a step of it, about a roadmap, or about all of them.
    pub fn roadmap_question(
        &self,
        roadmap: Option<String>,
        step: Option<String>,
    ) -> RoadmapQuestionReadOut {
        let roadmap = roadmap.as_deref().map(TreeId::new).transpose();
        let step = step.as_deref().map(StepId::new).transpose();
        let (question, turn) = match (roadmap, step) {
            (Ok(roadmap), Ok(step)) => self.0.roadmap_question(Chat::new(roadmap, step)),
            (Err(_), _) | (_, Err(_)) => (None, Turn::default()),
        };

        RoadmapQuestionReadOut {
            question: question.map(|held| Arc::new(HeldRoadmapQuestion(held))),
            turn: TurnOut::from(&turn),
        }
    }

    // What is typed and chosen by now, in the place of all that the field held. Nothing typed and no picture empties it.
    pub fn keep_roadmap_question(
        &self,
        question: Arc<HeldRoadmapQuestion>,
        text: String,
        picture: Option<QuestionPictureIn>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.keep_question", || {
            let picture = match picture {
                Some(picture) => Some(picture.typed()?),
                None => None,
            };

            Some(self.0.keep_roadmap_question(&question.0, text, picture))
        })
    }

    // Sends what stands in a field into a conversation, or into the one that it begins. Nothing is begun while another turn runs, or before what an earlier process left was taken up.
    pub fn ask_roadmap_coach(
        &self,
        question: Arc<HeldRoadmapQuestion>,
        thread: Option<String>,
        account: Option<String>,
    ) -> BegunCoachOut {
        BegunCoachOut::seated(account, |seat| {
            match thread.as_deref().map(ThreadId::new).transpose() {
                Ok(thread) => self.0.ask_roadmap_coach(&question.0, thread, seat),
                Err(_) => (None, Turn::default()),
            }
        })
    }

    // Goes on with what an earlier process left running, and asks for it once for each person.
    pub fn take_up_roadmap_coach(&self, account: Option<String>) -> BegunCoachOut {
        BegunCoachOut::seated(account, |seat| self.0.take_up_roadmap_coach(seat))
    }

    pub fn roadmap_sent_picture(&self, picture: String) -> SentPictureReadOut {
        let (sent, turn) = self.0.roadmap_sent_picture(&picture);

        SentPictureReadOut::new(sent, &turn)
    }

    // What an answer read, a row for each thing.
    pub fn roadmap_read_rows(&self, answer: String) -> RoadmapReadRowsOut {
        let (rows, turn) = match MessageId::new(&answer) {
            Ok(answer) => self.0.roadmap_answer_rows(answer),
            Err(_) => (Some(None), Turn::default()),
        };

        RoadmapReadRowsOut {
            rows: match rows {
                Some(Some(rows)) => RoadmapReadRowsState::Read {
                    rows: rows.iter().map(RoadmapReadRow::from).collect(),
                },
                Some(None) => RoadmapReadRowsState::Gone,
                None => RoadmapReadRowsState::NotRead,
            },
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapConversationRead")]
pub struct RoadmapConversationReadOut {
    // None where it could not be read. One that is not here is read, and has no title.
    pub conversation: Option<Arc<HeldRoadmapConversation>>,
    pub turn: TurnOut,
}

// A conversation at one moment, in the order it was said, of which a screen takes the messages in view.
#[derive(uniffi::Object)]
pub struct HeldRoadmapConversation(pub(crate) Held<RoomConversation>);

#[uniffi::export]
impl HeldRoadmapConversation {
    // Whether all that the person has is here. Until it is, nobody can say that the conversation is gone.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("roadmap.conversation_is_whole", || {
            self.0.shown().is_whole()
        })
    }

    // None where the conversation is not here.
    pub fn title(&self) -> Result<Option<String>, FailureOut> {
        FailureOut::or_read("roadmap.conversation_title", || {
            let conversation = self.0.shown().conversation()?;

            conversation.thread().title().map(str::to_owned)
        })
    }

    pub fn subject(&self) -> Result<Option<RoadmapChatSubject>, FailureOut> {
        FailureOut::or_read("roadmap.conversation_subject", || {
            self.0.shown().subject().map(RoadmapChatSubject::from)
        })
    }

    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("roadmap.message_count", || self.0.shown().count() as u32)
    }

    // Where a message stands, counted from none.
    pub fn place(&self, message: String) -> Result<Option<u32>, FailureOut> {
        FailureOut::or_read("roadmap.message_place", || {
            let message = MessageId::new(&message).ok()?;

            self.0.shown().place(&message).map(|place| place as u32)
        })
    }

    // What there is of the messages asked for.
    pub fn window(&self, first: u32, count: u32) -> Result<Vec<RoadmapMessageOut>, FailureOut> {
        FailureOut::or_read("roadmap.messages", || {
            let messages = self.0.shown().window(first as usize, count as usize);

            messages.iter().map(RoadmapMessageOut::from).collect()
        })
    }

    // The call that reports an answer, with its question and what the person adds. None where there is no such answer.
    pub fn report(
        &self,
        answer: String,
        words: String,
    ) -> Result<Option<Arc<DoorCall>>, FailureOut> {
        FailureOut::or_read("roadmap.report_answer", || {
            let answer = MessageId::new(&answer).ok()?;
            let report = self.0.shown().report(&answer, &words)?;
            let call = AccountCall::ReportAnswer(Secret::new(&report.text()));

            Some(Arc::new(DoorCall::from(&call)))
        })
    }
}

// What a conversation is about, by the names of now. None of a title where the roadmap is gone, or its name is not here yet.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapChatSubject {
    EveryRoadmap,
    Roadmap {
        id: String,
        title: Option<String>,
    },
    Step {
        id: String,
        label: String,
        roadmap: String,
        title: Option<String>,
    },
    // It was asked from the New step form, which an earlier version of the app asked Coach from.
    NewStep {
        roadmap: String,
        title: Option<String>,
    },
}

impl From<&Subject> for RoadmapChatSubject {
    fn from(subject: &Subject) -> Self {
        match subject {
            Subject::EveryRoadmap => RoadmapChatSubject::EveryRoadmap,
            Subject::Roadmap { tree, title } => RoadmapChatSubject::Roadmap {
                id: tree.text(),
                title: title.clone(),
            },
            Subject::Step {
                tree,
                title,
                step,
                label,
            } => RoadmapChatSubject::Step {
                id: step.as_str().to_owned(),
                label: label.clone(),
                roadmap: tree.text(),
                title: title.clone(),
            },
            Subject::NewStep { tree, title } => RoadmapChatSubject::NewStep {
                roadmap: tree.text(),
                title: title.clone(),
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapMessage")]
pub enum RoadmapMessageOut {
    Question {
        id: String,
        text: String,
        // By their ids, under which this phone may hold them.
        pictures: Vec<String>,
        at: Option<u64>,
    },
    Answer {
        id: String,
        text: String,
        at: Option<u64>,
        standing: RoadmapAnswerStanding,
        // None while it is being written, and where it read nothing.
        read: Option<RoadmapReadLine>,
        // What it wrote, in the order it was made, while it is being written too.
        receipts: Vec<RoadmapReceiptOut>,
        proposals: Vec<RoadmapProposalCardOut>,
    },
}

impl From<&RoomMessage<'_>> for RoadmapMessageOut {
    fn from(message: &RoomMessage<'_>) -> Self {
        match message {
            RoomMessage::Question(question) => RoadmapMessageOut::from(question),
            RoomMessage::Answer(answer) => RoadmapMessageOut::from(answer),
        }
    }
}

impl From<&RoomQuestion<'_>> for RoadmapMessageOut {
    fn from(question: &RoomQuestion<'_>) -> Self {
        let message = question.message();
        let pictures = question.pictures().iter();

        RoadmapMessageOut::Question {
            id: message.id().as_str().to_owned(),
            text: message.text().unwrap_or_default().to_owned(),
            pictures: pictures.map(|picture| picture.id().to_owned()).collect(),
            at: message.at().map(EpochMillis::millis),
        }
    }
}

impl From<&RoomAnswer<'_>> for RoadmapMessageOut {
    fn from(answer: &RoomAnswer<'_>) -> Self {
        let message = answer.message();

        RoadmapMessageOut::Answer {
            id: message.id().as_str().to_owned(),
            text: message.text().unwrap_or_default().to_owned(),
            at: message.at().map(EpochMillis::millis),
            standing: RoadmapAnswerStanding::from(answer.standing()),
            read: answer.read().map(RoadmapReadLine::from),
            receipts: answer.receipts().iter().map(RoadmapReceiptOut::from).collect(),
            proposals: answer
                .proposals()
                .iter()
                .map(|card| RoadmapProposalCardOut::from(*card))
                .collect(),
        }
    }
}

// Where an answer stands with the person who waits for it.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapAnswerStanding {
    // This phone's turn is not over. What it did last is none until a call has run.
    Working { latest: Option<RoadmapAbilityOut> },
    WorkingElsewhere,
    Whole,
    // It ended before all was said.
    CutShort,
    Declined,
    Failed,
    Stopped,
    Interrupted,
}

impl From<AnswerStanding<RoadmapAbility>> for RoadmapAnswerStanding {
    fn from(standing: AnswerStanding<RoadmapAbility>) -> Self {
        match standing {
            AnswerStanding::Working(latest) => RoadmapAnswerStanding::Working {
                latest: latest.map(RoadmapAbilityOut::from),
            },
            AnswerStanding::WorkingElsewhere => RoadmapAnswerStanding::WorkingElsewhere,
            AnswerStanding::Whole => RoadmapAnswerStanding::Whole,
            AnswerStanding::CutShort => RoadmapAnswerStanding::CutShort,
            AnswerStanding::Declined => RoadmapAnswerStanding::Declined,
            AnswerStanding::Failed => RoadmapAnswerStanding::Failed,
            AnswerStanding::Stopped => RoadmapAnswerStanding::Stopped,
            AnswerStanding::Interrupted => RoadmapAnswerStanding::Interrupted,
        }
    }
}

// What Coach may read and do in the roadmaps.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapAbility")]
pub enum RoadmapAbilityOut {
    GetTree,
    GetNodes,
    FindNodes,
    GetProgress,
    GetDiagnostics,
    ListTrees,
    SetProgress,
    UpdateNode,
    CreateNode,
    Connect,
    Propose,
}

impl From<RoadmapAbility> for RoadmapAbilityOut {
    fn from(ability: RoadmapAbility) -> Self {
        match ability {
            RoadmapAbility::Read(ReadAbility::GetTree) => RoadmapAbilityOut::GetTree,
            RoadmapAbility::Read(ReadAbility::GetNodes) => RoadmapAbilityOut::GetNodes,
            RoadmapAbility::Read(ReadAbility::FindNodes) => RoadmapAbilityOut::FindNodes,
            RoadmapAbility::Read(ReadAbility::GetProgress) => RoadmapAbilityOut::GetProgress,
            RoadmapAbility::Read(ReadAbility::GetDiagnostics) => RoadmapAbilityOut::GetDiagnostics,
            RoadmapAbility::Read(ReadAbility::ListTrees) => RoadmapAbilityOut::ListTrees,
            RoadmapAbility::Write(WriteAbility::SetProgress) => RoadmapAbilityOut::SetProgress,
            RoadmapAbility::Write(WriteAbility::UpdateNode) => RoadmapAbilityOut::UpdateNode,
            RoadmapAbility::Write(WriteAbility::CreateNode) => RoadmapAbilityOut::CreateNode,
            RoadmapAbility::Write(WriteAbility::Connect) => RoadmapAbilityOut::Connect,
            RoadmapAbility::Propose => RoadmapAbilityOut::Propose,
        }
    }
}

// What an answer rests on, in one line.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapReadLine {
    Roadmaps { count: u32 },
    // One, with those of its steps that were read, each once. There are none where Coach read something else of it.
    Roadmap { steps: u32, has_photo: bool },
}

impl From<ReadLine> for RoadmapReadLine {
    fn from(line: ReadLine) -> Self {
        match line {
            ReadLine::Roadmaps(count) => RoadmapReadLine::Roadmaps {
                count: count as u32,
            },
            ReadLine::Roadmap { steps, has_photo } => RoadmapReadLine::Roadmap {
                steps: steps as u32,
                has_photo,
            },
        }
    }
}

// One write of an answer's that stood, by the name its step had then.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapReceipt")]
pub struct RoadmapReceiptOut {
    pub roadmap: String,
    pub step: String,
    pub label: String,
    pub change: RoadmapReceiptChange,
    pub is_undone: bool,
    // Whether its step is still there to be opened.
    pub is_shown: bool,
}

impl From<&RoomReceipt> for RoadmapReceiptOut {
    fn from(held: &RoomReceipt) -> Self {
        let receipt = held.receipt();

        RoadmapReceiptOut {
            roadmap: receipt.tree().text(),
            step: receipt.step().as_str().to_owned(),
            label: receipt.label().to_owned(),
            change: RoadmapReceiptChange::from(receipt.change()),
            is_undone: held.is_undone(),
            is_shown: held.is_shown(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapReceiptChange {
    Completed,
    Reset,
    Renamed,
    Described,
    Relinked,
    // More of it than one of these.
    Changed,
    // By their words.
    AddedSubtasks { subtasks: Vec<String> },
    // With the names of the steps it follows.
    Created { follows: Vec<String> },
    // With the name of the step it follows from then on.
    Linked { follows: String },
    // It filled the New step form of an earlier version of the app, and wrote nothing.
    Drafted { rows: Vec<RoadmapFormRow> },
}

impl From<&ReceiptChange> for RoadmapReceiptChange {
    fn from(change: &ReceiptChange) -> Self {
        match change {
            ReceiptChange::Completed => RoadmapReceiptChange::Completed,
            ReceiptChange::Reset => RoadmapReceiptChange::Reset,
            ReceiptChange::Renamed => RoadmapReceiptChange::Renamed,
            ReceiptChange::Described => RoadmapReceiptChange::Described,
            ReceiptChange::Relinked => RoadmapReceiptChange::Relinked,
            ReceiptChange::Changed => RoadmapReceiptChange::Changed,
            ReceiptChange::AddedSubtasks(subtasks) => RoadmapReceiptChange::AddedSubtasks {
                subtasks: subtasks.clone(),
            },
            ReceiptChange::Created(follows) => RoadmapReceiptChange::Created {
                follows: follows.clone(),
            },
            ReceiptChange::Linked(follows) => RoadmapReceiptChange::Linked {
                follows: follows.clone(),
            },
            ReceiptChange::Drafted(rows) => RoadmapReceiptChange::Drafted {
                rows: rows.iter().map(|row| RoadmapFormRow::from(*row)).collect(),
            },
        }
    }
}

// A row of the New step form.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapFormRow {
    Label,
    Description,
    Kind,
    Requires,
    Opens,
    Links,
}

impl From<FormField> for RoadmapFormRow {
    fn from(field: FormField) -> Self {
        match field {
            FormField::Label => RoadmapFormRow::Label,
            FormField::Description => RoadmapFormRow::Description,
            FormField::Kind => RoadmapFormRow::Kind,
            FormField::Requires => RoadmapFormRow::Requires,
            FormField::Opens => RoadmapFormRow::Opens,
            FormField::Links => RoadmapFormRow::Links,
        }
    }
}

#[derive(uniffi::Record)]
pub struct RoadmapReadRowsOut {
    pub rows: RoadmapReadRowsState,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapReadRowsState {
    Read { rows: Vec<RoadmapReadRow> },
    // The answer is not here any more.
    Gone,
    NotRead,
}

// One thing that Coach read for an answer.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapReadRow {
    Roadmaps {
        count: u32,
    },
    Roadmap {
        // None where it is gone.
        title: Option<String>,
        steps: u32,
        // None where Coach was not told of each.
        done: Option<u32>,
    },
    // Where it asked for nothing by name, it read the step as the Board shows it.
    Step {
        label: String,
        fields: Vec<RoadmapStepField>,
    },
    Progress {
        done: u32,
    },
    Found {
        count: u32,
    },
    Problems,
}

impl From<&ReadRow> for RoadmapReadRow {
    fn from(row: &ReadRow) -> Self {
        match row {
            ReadRow::Roadmaps(count) => RoadmapReadRow::Roadmaps {
                count: *count as u32,
            },
            ReadRow::Roadmap { title, steps, done } => RoadmapReadRow::Roadmap {
                title: title.clone(),
                steps: *steps as u32,
                done: done.map(|done| done as u32),
            },
            ReadRow::Step { label, fields } => RoadmapReadRow::Step {
                label: label.clone(),
                fields: fields.iter().map(|field| RoadmapStepField::from(*field)).collect(),
            },
            ReadRow::Progress(done) => RoadmapReadRow::Progress { done: *done as u32 },
            ReadRow::Found(count) => RoadmapReadRow::Found {
                count: *count as u32,
            },
            ReadRow::Problems => RoadmapReadRow::Problems,
        }
    }
}

// What Coach may read of a step.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapStepField {
    Id,
    Label,
    Kind,
    State,
    Prerequisites,
    UnlockCount,
    Summary,
    Description,
    Links,
    Subtasks,
    Opens,
}

impl From<StepField> for RoadmapStepField {
    fn from(field: StepField) -> Self {
        match field {
            StepField::Id => RoadmapStepField::Id,
            StepField::Label => RoadmapStepField::Label,
            StepField::Kind => RoadmapStepField::Kind,
            StepField::State => RoadmapStepField::State,
            StepField::Prerequisites => RoadmapStepField::Prerequisites,
            StepField::UnlockCount => RoadmapStepField::UnlockCount,
            StepField::Summary => RoadmapStepField::Summary,
            StepField::Description => RoadmapStepField::Description,
            StepField::Links => RoadmapStepField::Links,
            StepField::Subtasks => RoadmapStepField::Subtasks,
            StepField::Opens => RoadmapStepField::Opens,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapConversationsRead")]
pub struct RoadmapConversationsReadOut {
    // None where they could not be read.
    pub conversations: Option<Arc<HeldRoadmapConversations>>,
    pub turn: TurnOut,
}

// The conversations at one moment, of which a screen takes the rows in view.
#[derive(uniffi::Object)]
pub struct HeldRoadmapConversations(Held<ConversationList>);

#[uniffi::export]
impl HeldRoadmapConversations {
    // Whether every conversation is here. Until it is, nobody can say that there is none.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("roadmap.conversations_are_whole", || {
            self.0.shown().is_whole()
        })
    }

    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("roadmap.conversation_count", || {
            self.0.shown().count() as u32
        })
    }

    // How many of the first are about the roadmap that is open.
    pub fn current(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("roadmap.current_conversations", || {
            self.0.shown().current() as u32
        })
    }

    // Where a conversation stands, counted from none.
    pub fn place(&self, thread: String) -> Result<Option<u32>, FailureOut> {
        FailureOut::or_read("roadmap.conversation_place", || {
            let thread = ThreadId::new(&thread).ok()?;

            self.0.shown().place(&thread).map(|place| place as u32)
        })
    }

    // What there is of the rows asked for.
    pub fn window(
        &self,
        first: u32,
        count: u32,
    ) -> Result<Vec<RoadmapConversationRowOut>, FailureOut> {
        FailureOut::or_read("roadmap.conversation_rows", || {
            let rows = self.0.shown().window(first as usize, count as usize).into_iter();

            rows.map(RoadmapConversationRowOut::from).collect()
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapConversationRow")]
pub struct RoadmapConversationRowOut {
    pub thread: String,
    pub title: Option<String>,
    pub subject: RoadmapChatSubject,
    // None where nothing was said in it yet.
    pub last_said_at: Option<u64>,
    // Whether this phone's turn runs in it.
    pub is_answering: bool,
    // The last thing that Coach proposed in it.
    pub proposal: Option<RoadmapMadeProposalOut>,
}

impl From<&ListedConversation> for RoadmapConversationRowOut {
    fn from(listed: &ListedConversation) -> Self {
        let row = listed.row();

        RoadmapConversationRowOut {
            thread: row.thread().id().as_str().to_owned(),
            title: row.thread().title().map(str::to_owned),
            subject: RoadmapChatSubject::from(listed.subject()),
            last_said_at: row.at().map(EpochMillis::millis),
            is_answering: listed.is_answering(),
            proposal: row.proposal().map(RoadmapMadeProposalOut::from),
        }
    }
}

// A proposal as the row of its conversation tells of it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapMadeProposal")]
pub struct RoadmapMadeProposalOut {
    pub changes: u32,
    pub state: RoadmapProposalState,
    pub is_undone: bool,
}

impl From<&MadeProposal> for RoadmapMadeProposalOut {
    fn from(proposal: &MadeProposal) -> Self {
        RoadmapMadeProposalOut {
            changes: proposal.changes() as u32,
            state: RoadmapProposalState::from(proposal.state()),
            is_undone: proposal.is_undone(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapQuestionRead")]
pub struct RoadmapQuestionReadOut {
    // None where the field could not be read, and none for what is no roadmap's or step's id.
    pub question: Option<Arc<HeldRoadmapQuestion>>,
    pub turn: TurnOut,
}

// The field of a chat as it stood when it was opened. What is typed since is kept over it, so it goes to nobody else.
#[derive(uniffi::Object)]
pub struct HeldRoadmapQuestion(Held<ChatField<Chat>>);

#[uniffi::export]
impl HeldRoadmapQuestion {
    // Empty where nothing is typed.
    pub fn text(&self) -> Result<String, FailureOut> {
        FailureOut::or_read("roadmap.question_text", || {
            let typed = self.0.shown().typed();

            typed.map(|typed| typed.draft().text().to_owned()).unwrap_or_default()
        })
    }

    pub fn picture(&self) -> Result<Option<KeptPictureOut>, FailureOut> {
        FailureOut::or_read("roadmap.question_picture", || {
            self.0.shown().typed().and_then(KeptPictureOut::new)
        })
    }
}

#[cfg(test)]
mod tests {
    use device_kit::draft::{Draft, RecordWrite};
    use device_roadmap::drawn::RoadmapScope;
    use sync_core::id::RecordId;
    use sync_core::json::Json;

    use super::*;
    use crate::coach_pictures::SentPictureOut;
    use crate::roadmap::RoadmapEndOut;
    use crate::roadmap_proposals::{
        HeldRoadmapProposal, OpenedProposalOut, ProposalEndOut, ProposedChangeOut,
        ProposedHeadline, RoadmapProposalOut, RoadmapProposalRefusal,
    };
    use crate::testing::Folder;

    fn tree() -> TreeId {
        TreeId::new("t_000000000000000a").unwrap()
    }

    fn json(json: &str) -> Json {
        Json::parse(json.replace("TREE", &tree().text()).as_bytes()).unwrap()
    }

    fn record(type_name: &'static str, id: &str, fields: &[(&'static str, &str)]) -> RecordWrite {
        let record = RecordWrite::create(type_name, RecordId::named(id));

        fields.iter().fold(record, |record, (field, value)| {
            record.with_value(field, json(value))
        })
    }

    // A roadmap of two steps, and a conversation about it whose answer marked one done and proposes to rename it and to let the other go.
    fn planted(folder: &Folder) {
        let named = RecordWrite::new("meta", "meta");
        let named = named.with_value("title", json(r#""Original roadmap""#));
        let steps = Draft::new()
            .with(record("node", "big", &[("label", r#""Big task""#)]))
            .with(record("node", "small", &[("label", r#""Small task""#)]));

        let thread = record(
            "coachThread",
            "big-talk",
            &[("title", r#""Big talk""#), ("treeId", r#""TREE""#)],
        );
        let asked = record(
            "coachMessage",
            "big-question",
            &[
                ("threadId", r#""big-talk""#),
                ("role", r#""user""#),
                ("at", "1000"),
                ("text", r#""Next task?""#),
            ],
        );
        let calls = r#"[{"ability":"get_tree","treeId":"TREE","outcome":"ok","steps":2,"fresh":2,"done":1}]"#;
        let receipts =
            r#"[{"treeId":"TREE","nodeId":"big","label":"Big task","change":"completed"}]"#;
        let answered = record(
            "coachMessage",
            "big-answer",
            &[
                ("threadId", r#""big-talk""#),
                ("role", r#""coach""#),
                ("at", "2000"),
                ("state", r#""completed""#),
                ("text", r#""Big task is done.""#),
                ("calls", calls),
                ("receipts", receipts),
            ],
        );
        let changes = r#"[{"op":"rename","nodeId":"big","label":"Bigger task"},{"op":"remove_step","nodeId":"small"}]"#;
        let proposed = record(
            "coachProposal",
            "big-proposal",
            &[
                ("threadId", r#""big-talk""#),
                ("messageId", r#""big-answer""#),
                ("treeId", r#""TREE""#),
                ("base", "[]"),
                ("changes", changes),
                ("state", r#""pending""#),
            ],
        );

        folder.plant_roadmaps(vec![
            (
                RoadmapScope::Account,
                Draft::new().with(record("tree", &tree().text(), &[])),
            ),
            (RoadmapScope::Tree(tree()), Draft::new().with(named)),
            (RoadmapScope::Tree(tree()), steps),
            (
                RoadmapScope::Account,
                Draft::new().with(thread).with(asked).with(answered).with(proposed),
            ),
        ]);
    }

    fn talk(device: &Device, thread: &str) -> Arc<HeldRoadmapConversation> {
        device.roadmap_conversation(thread.to_owned()).conversation.unwrap()
    }

    fn open(device: &Device) -> (Arc<HeldRoadmapProposal>, RoadmapProposalOut) {
        let talk = talk(device, "big-talk");
        match device.open_roadmap_proposal(talk, "big-proposal".to_owned()).opened {
            OpenedProposalOut::Read { proposal } => {
                let read = proposal.read().unwrap();
                (proposal, read)
            }
            OpenedProposalOut::Gone | OpenedProposalOut::NotRead => panic!("it is not open"),
        }
    }

    #[test]
    fn a_conversation_crosses_with_what_its_answer_read_wrote_and_proposes() {
        let folder = Folder::new("roadmap_talk");
        planted(&folder);
        let device = folder.device();

        let big = talk(&device, "big-talk");
        let subject = RoadmapChatSubject::Roadmap {
            id: tree().text(),
            title: Some("Original roadmap".to_owned()),
        };
        assert_eq!(big.title().unwrap(), Some("Big talk".to_owned()));
        assert_eq!(big.subject().unwrap(), Some(subject));
        assert_eq!(big.place("big-answer".to_owned()).unwrap(), Some(1));
        let change = |label: &str, headline| ProposedChangeOut {
            label: label.to_owned(),
            headline,
        };
        let renames = ProposedHeadline::Renames {
            from: Some("Big task".to_owned()),
        };
        let expected = vec![
            RoadmapMessageOut::Question {
                id: "big-question".to_owned(),
                text: "Next task?".to_owned(),
                pictures: vec![],
                at: Some(1000),
            },
            RoadmapMessageOut::Answer {
                id: "big-answer".to_owned(),
                text: "Big task is done.".to_owned(),
                at: Some(2000),
                standing: RoadmapAnswerStanding::Whole,
                read: Some(RoadmapReadLine::Roadmap {
                    steps: 2,
                    has_photo: false,
                }),
                receipts: vec![RoadmapReceiptOut {
                    roadmap: tree().text(),
                    step: "big".to_owned(),
                    label: "Big task".to_owned(),
                    change: RoadmapReceiptChange::Completed,
                    is_undone: false,
                    is_shown: true,
                }],
                proposals: vec![RoadmapProposalCardOut {
                    id: "big-proposal".to_owned(),
                    roadmap: tree().text(),
                    state: RoadmapProposalState::Pending,
                    is_undone: false,
                    count: 2,
                    first: vec![
                        change("Bigger task", renames),
                        change("Small task", ProposedHeadline::Removes),
                    ],
                }],
            },
        ];
        assert_eq!(big.window(0, 5).unwrap(), expected);

        let rows = device.roadmap_read_rows("big-answer".to_owned()).rows;
        let read = RoadmapReadRow::Roadmap {
            title: Some("Original roadmap".to_owned()),
            steps: 2,
            done: Some(1),
        };
        assert_eq!(rows, RoadmapReadRowsState::Read { rows: vec![read] });
        let gone = device.roadmap_read_rows("gone-answer".to_owned()).rows;
        assert_eq!(gone, RoadmapReadRowsState::Gone);

        let list = device.roadmap_conversations(Some(tree().text()), None);
        let list = list.conversations.unwrap();
        let places = ["big-talk", "gone-talk", ""].map(|id| list.place(id.to_owned()).unwrap());
        assert_eq!(places, [Some(0), None, None]);
        assert_eq!((list.count().unwrap(), list.current().unwrap()), (1, 1));
        let row = list.window(0, u32::MAX).unwrap().remove(0);
        let proposal = RoadmapMadeProposalOut {
            changes: 2,
            state: RoadmapProposalState::Pending,
            is_undone: false,
        };
        assert_eq!(
            (row.last_said_at, row.proposal),
            (Some(2000), Some(proposal))
        );
    }

    #[test]
    fn a_proposal_crosses_with_all_it_would_do_and_its_record_with_what_it_did() {
        let folder = Folder::new("roadmap_proposal");
        planted(&folder);
        let device = folder.device();

        let named = |out: &RoadmapProposalOut| -> Vec<(String, Option<String>, bool)> {
            let changes = out.changes.iter();
            changes
                .map(|row| {
                    (
                        row.change.label.clone(),
                        row.renamed.clone(),
                        row.is_removed,
                    )
                })
                .collect()
        };
        let renamed = ("Bigger task".to_owned(), Some("Big task".to_owned()), false);
        let removed = ("Small task".to_owned(), None, true);
        let (held, review) = open(&device);
        assert_eq!(named(&review), [renamed.clone(), removed.clone()]);
        assert!(review.changes[1].before.is_some() && review.changes[1].cost.is_some());
        let after = review.after.map(|after| (after.done, after.total));
        assert_eq!(after, Some((0, 1)));
        assert_eq!(
            (review.state, review.refusal),
            (RoadmapProposalState::Pending, None)
        );

        let applied = device.apply_roadmap_proposal(held);
        let done = ProposalEndOut::Done {
            state: RoadmapProposalState::Applied,
        };
        assert_eq!(applied.end, done);
        let (_, record) = open(&device);
        assert_eq!(named(&record), [renamed, removed]);
        assert_eq!(record.state, RoadmapProposalState::Applied);
        assert_eq!((record.after, record.is_unfinished), (None, false));
        let rejected =
            device.reject_roadmap_proposal(talk(&device, "big-talk"), "big-proposal".to_owned());
        assert_eq!(rejected.end, done);

        let list = device.roadmap_conversations(None, None).conversations.unwrap();
        for _ in 0..2 {
            let deleted = device.delete_roadmap_conversation(list.clone(), "big-talk".to_owned());
            assert!(matches!(deleted.end, RoadmapEndOut::Done { .. }));
        }
        let gone = talk(&device, "big-talk");
        assert_eq!(
            (gone.title().unwrap(), gone.is_whole().unwrap()),
            (None, true)
        );
        let rejected = device.reject_roadmap_proposal(gone.clone(), "big-proposal".to_owned());
        let refused = ProposalEndOut::Refused {
            why: RoadmapProposalRefusal::Gone,
        };
        assert_eq!(rejected.end, refused);
        let opened = device.open_roadmap_proposal(gone, "big-proposal".to_owned()).opened;
        assert!(matches!(opened, OpenedProposalOut::Gone));
    }

    // It was deleted on another phone, and this one has yet to hear that what Coach proposed for it went too.
    #[test]
    fn a_proposal_has_a_graph_for_as_long_as_its_roadmap_is_here() {
        let folder = Folder::new("roadmap_graphless");
        planted(&folder);
        assert!(open(&folder.device()).1.has_graph);

        let gone = RecordWrite::delete("tree", RecordId::named(&tree().text()));
        folder.plant_roadmaps(vec![(RoadmapScope::Account, Draft::new().with(gone))]);
        assert!(!open(&folder.device()).1.has_graph);
    }

    #[test]
    fn what_is_no_id_reads_nothing_of_a_roadmap_s_coach_and_writes_nothing() {
        let folder = Folder::new("roadmap_ids");
        let device = folder.device();
        let nothing = Some(String::new());
        assert!(device.roadmap_conversation(String::new()).conversation.is_none());
        assert!(device.roadmap_conversations(None, nothing.clone()).conversations.is_none());
        assert!(device.roadmap_question(nothing, None).question.is_none());
        let rows = device.roadmap_read_rows(String::new()).rows;
        assert_eq!(rows, RoadmapReadRowsState::Gone);

        let list = device.roadmap_conversations(None, None).conversations.unwrap();
        let deleted = device.delete_roadmap_conversation(list, String::new());
        assert_eq!(deleted.end, RoadmapEndOut::NotWritten);

        let field = || device.roadmap_question(None, None).question.unwrap();
        let kept = |id: &str| {
            let picture = QuestionPictureIn::Chosen {
                id: id.to_owned(),
                media_type: "image/png".to_owned(),
                original: vec![1],
                model: vec![2],
            };
            device.keep_roadmap_question(field(), "Big task?".to_owned(), Some(picture)).end
        };
        assert_eq!(kept("too-short"), RoadmapEndOut::NotWritten);
        assert_eq!(field().text().unwrap(), "");

        let id = "picture-of-the-big-task";
        assert!(matches!(kept(id), RoadmapEndOut::Done { .. }));
        let held = field();
        let picture = held.picture().unwrap().unwrap();
        assert_eq!(held.text().unwrap(), "Big task?");
        assert_eq!((picture.id.as_str(), picture.bytes), (id, Some(vec![1])));
        let sent = device.roadmap_sent_picture(id.to_owned()).picture;
        assert!(matches!(sent, SentPictureOut::Here { bytes } if bytes == [1]));
    }

    #[test]
    fn what_coach_may_do_in_the_roadmaps_keeps_its_name() {
        for ability in ReadAbility::all() {
            let told = RoadmapAbilityOut::from(RoadmapAbility::Read(ability));
            assert_eq!(format!("{told:?}"), format!("{ability:?}"));
        }
        for ability in WriteAbility::all() {
            let told = RoadmapAbilityOut::from(RoadmapAbility::Write(ability));
            assert_eq!(format!("{told:?}"), format!("{ability:?}"));
        }
        for field in StepField::all() {
            let told = format!("{:?}", RoadmapStepField::from(field));
            assert_eq!(told, format!("{field:?}"));
        }
        for row in FormField::all() {
            assert_eq!(
                format!("{:?}", RoadmapFormRow::from(row)),
                format!("{row:?}")
            );
        }
    }
}
