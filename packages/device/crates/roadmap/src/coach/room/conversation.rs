use std::collections::{BTreeMap, BTreeSet};

use device_coach::answer_report::AnswerReport;
use device_coach::asked::SentPicture;
use device_coach::end::AnswerStanding;
use device_kit::acts::Held;
use product_roadmap::coach::{CoachMessage, MessageRole, MessageState, Payload, WriteFateKind};
use product_roadmap::ids::{MessageId, StepId, ThreadId, TreeId};
use sync_core::json::Json;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::ability::RoadmapAbility;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::conversation::Conversation;
use crate::coach::records::picture::MessagePictures;
use crate::coach::records::recorded::{RecordedAbility, RecordedCall, RecordedReceipt};
use crate::coach::records::running_mark::{CoachRun, RunningMark};
use crate::coach::room::answer_reading::{AnswerReading, ReadLine};
use crate::coach::room::names::{RoomNames, Subject};
use crate::coach::room::proposal_card::ProposalCard;
use crate::drawn::RoadmapScope;
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// What an answer tells of one write, with what became of that since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomReceipt {
    receipt: RecordedReceipt,
    is_undone: bool,
    // Whether its step is still there to be opened.
    is_shown: bool,
}

impl RoomReceipt {
    pub fn receipt(&self) -> &RecordedReceipt {
        &self.receipt
    }

    pub fn is_undone(&self) -> bool {
        self.is_undone
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }
}

// An answer as the room draws it, with what stands under its words.
#[derive(Clone, PartialEq)]
pub struct RoomAnswer<'c> {
    message: &'c CoachMessage,
    standing: AnswerStanding<RoadmapAbility>,
    // None while it is being written, and of an answer without words.
    read: Option<ReadLine>,
    receipts: &'c [RoomReceipt],
    proposals: Vec<&'c ProposalCard>,
}

impl<'c> RoomAnswer<'c> {
    pub fn message(&self) -> &'c CoachMessage {
        self.message
    }

    pub fn standing(&self) -> AnswerStanding<RoadmapAbility> {
        self.standing
    }

    pub fn read(&self) -> Option<ReadLine> {
        self.read
    }

    // In the order they were made, those of a turn that still runs among them.
    pub fn receipts(&self) -> &'c [RoomReceipt] {
        self.receipts
    }

    pub fn proposals(&self) -> &[&'c ProposalCard] {
        &self.proposals
    }
}

// A question with the pictures that were sent with it.
#[derive(Clone, PartialEq)]
pub struct RoomQuestion<'c> {
    message: &'c CoachMessage,
    pictures: Vec<SentPicture>,
}

impl<'c> RoomQuestion<'c> {
    pub fn message(&self) -> &'c CoachMessage {
        self.message
    }

    pub fn pictures(&self) -> &[SentPicture] {
        &self.pictures
    }
}

#[derive(Clone, PartialEq)]
pub enum RoomMessage<'c> {
    Question(RoomQuestion<'c>),
    Answer(RoomAnswer<'c>),
}

// A conversation at one moment, in the order it was said. It never changes, so a list reads it in windows.
#[derive(Clone)]
pub struct RoomConversation {
    // None where it is gone, and then nothing is said in it.
    conversation: Option<Conversation>,
    subject: Option<Subject>,
    // The phone's own rows of the turns it runs in it.
    marks: Vec<RunningMark>,
    receipts: BTreeMap<MessageId, Vec<RoomReceipt>>,
    cards: Vec<ProposalCard>,
    is_whole: bool,
}

impl RoomConversation {
    pub fn conversation(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    // None of one that is gone.
    pub fn subject(&self) -> Option<&Subject> {
        self.subject.as_ref()
    }

    // Whether all that Coach's records say is here. Until it is, a conversation that is not found is not known to be gone.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn count(&self) -> usize {
        self.messages().len()
    }

    pub fn place(&self, message: &MessageId) -> Option<usize> {
        self.messages().iter().position(|held| held.id() == message)
    }

    // The messages from a place on, as many as asked for or as there are.
    pub fn window(&self, first: usize, count: usize) -> Vec<RoomMessage<'_>> {
        let messages = self.messages().iter().enumerate().skip(first).take(count);

        messages.map(|(place, message)| self.shown(place, message)).collect()
    }

    // What a person reports of an answer, with the question that it was given to. None where there is no such answer.
    pub fn report(&self, answer: &MessageId, words: &str) -> Option<AnswerReport> {
        let place = self.place(answer)?;
        let answer = self.messages().get(place)?;
        if answer.role() != Some(MessageRole::Coach) {
            return None;
        }

        let question = self.question(place);
        Some(AnswerReport::new(
            words,
            question.and_then(CoachMessage::text).unwrap_or_default(),
            question.is_some_and(RoomConversation::has_picture),
            answer.text().unwrap_or_default(),
        ))
    }

    fn messages(&self) -> &[CoachMessage] {
        self.conversation.as_ref().map(Conversation::messages).unwrap_or_default()
    }

    // The question that an answer was given to: what the person said last before it.
    fn question(&self, answer: usize) -> Option<&CoachMessage> {
        let before = self.messages().iter().take(answer);

        before.rev().find(|said| said.role() != Some(MessageRole::Coach))
    }

    fn has_picture(question: &CoachMessage) -> bool {
        !MessagePictures::new(&[question]).listed().is_empty()
    }

    fn shown<'c>(&'c self, place: usize, message: &'c CoachMessage) -> RoomMessage<'c> {
        match message.role() {
            Some(MessageRole::Coach) => {}
            Some(MessageRole::Person) | None => {
                return RoomMessage::Question(RoomQuestion {
                    message,
                    pictures: MessagePictures::new(&[message]).listed().to_vec(),
                });
            }
        }

        let standing = self.standing(message);
        let has_words = message.text().is_some_and(|text| !text.is_empty());
        let has_photo = self.question(place).is_some_and(RoomConversation::has_picture);
        let read = match standing.is_working() {
            false if has_words => AnswerReading::new(message).line(has_photo),
            true | false => None,
        };
        let is_of_answer = |card: &&ProposalCard| card.message() == Some(message.id());

        RoomMessage::Answer(RoomAnswer {
            message,
            standing,
            read,
            receipts: self.receipts.get(message.id()).map(Vec::as_slice).unwrap_or_default(),
            proposals: self.cards.iter().filter(is_of_answer).collect(),
        })
    }

    fn standing(&self, answer: &CoachMessage) -> AnswerStanding<RoadmapAbility> {
        let mark = self.marks.iter().find(|mark| mark.message() == answer.id());

        match (answer.state(), mark) {
            (MessageState::Running | MessageState::Interrupted, Some(mark)) => {
                AnswerStanding::Working(mark.latest())
            }
            (MessageState::Running, None) => AnswerStanding::WorkingElsewhere,
            (MessageState::Interrupted, None) => AnswerStanding::Interrupted,
            (MessageState::Completed, _) if answer.truncated() => AnswerStanding::CutShort,
            (MessageState::Completed, _) => AnswerStanding::Whole,
            (MessageState::Declined, _) => AnswerStanding::Declined,
            (MessageState::Failed, _) => AnswerStanding::Failed,
            (MessageState::Stopped, _) => AnswerStanding::Stopped,
        }
    }
}

// A conversation as the phone draws it at a moment, with whose it is.
#[derive(Clone)]
pub struct ReadConversation {
    thread: ThreadId,
}

impl ReadConversation {
    pub fn new(thread: ThreadId) -> ReadConversation {
        ReadConversation { thread }
    }

    fn conversation(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<RoomConversation, ReadingError> {
        let is_whole = reading.is_whole(RoadmapScope::Account)?;
        let Some(held) = CoachReading::new(reading).conversation(&self.thread)? else {
            return Ok(RoomConversation {
                conversation: None,
                subject: None,
                marks: Vec::new(),
                receipts: BTreeMap::new(),
                cards: Vec::new(),
                is_whole,
            });
        };

        let is_said =
            |mark: &RunningMark| held.messages().iter().any(|it| it.id() == mark.message());
        let mut marks = CoachReading::new(reading).marks()?;
        marks.retain(is_said);

        let mut told = Vec::new();
        for message in held.messages() {
            let mark = marks.iter().find(|mark| mark.message() == message.id());
            told.push((message.id(), ReadConversation::receipts(message, mark)));
        }
        let mut asked: BTreeMap<TreeId, BTreeSet<StepId>> = BTreeMap::new();
        for (_, receipt) in told.iter().flat_map(|(_, receipts)| receipts) {
            asked.entry(receipt.tree()).or_default().insert(receipt.step().clone());
        }
        if let Some(tree) = held.thread().tree() {
            asked.entry(tree).or_default().extend(held.thread().step().cloned());
        }
        let names = RoomNames::read(reading, &asked)?;

        let is_undone = |message: &MessageId, place: usize| {
            held.fates().iter().any(|fate| {
                fate.message() == Some(message)
                    && fate.receipt() == Some(place as u64)
                    && fate.fate() == Some(WriteFateKind::Undone)
            })
        };
        let receipts = told.into_iter().map(|(message, receipts)| {
            let receipts = receipts.into_iter().map(|(place, receipt)| RoomReceipt {
                is_undone: is_undone(message, place),
                is_shown: names.label(receipt.tree(), receipt.step()).is_some(),
                receipt,
            });
            (message.clone(), receipts.collect())
        });
        let receipts = receipts.collect();

        let mut cards = Vec::new();
        for (proposal, state) in held.proposals() {
            cards.extend(ProposalCard::read(reading, proposal, *state)?);
        }

        let mut calls = held.messages().iter().flat_map(RecordedCall::listed);
        let is_of_new_step = calls.any(|call| call.ability() == RecordedAbility::Draft);
        Ok(RoomConversation {
            subject: Some(names.subject(held.thread(), is_of_new_step)),
            conversation: Some(held),
            marks,
            receipts,
            cards,
            is_whole,
        })
    }

    // Each that can be read, by the place that its fate names it by. Until a turn is over they stand on the phone's own row of it.
    fn receipts(
        message: &CoachMessage,
        mark: Option<&RunningMark>,
    ) -> Vec<(usize, RecordedReceipt)> {
        let written = message.receipts().map(Payload::as_str);
        let written = written.and_then(|receipts| Json::parse(receipts.as_bytes()).ok());
        let told = match (written, mark) {
            (Some(written), _) => written.as_array().unwrap_or_default().to_vec(),
            (None, Some(mark)) => mark.runs().iter().filter_map(CoachRun::told_receipt).collect(),
            (None, None) => Vec::new(),
        };

        let told = told.iter().map(RecordedReceipt::new).enumerate();
        told.filter_map(|(place, receipt)| Some((place, receipt?))).collect()
    }
}

impl ReadingFunction for ReadConversation {
    type Answer = Result<Held<RoomConversation>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let conversation = RoadmapReading::new(store).and_then(|mut reading| {
            let conversation = self.conversation(&mut reading)?;
            Ok(Held::new(reading.binding().cloned(), conversation))
        });

        ReadingError::answered(conversation)
    }
}
