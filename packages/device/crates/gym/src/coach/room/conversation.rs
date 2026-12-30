use device_coach::answer_report::AnswerReport;
use device_kit::acts::Held;
use product_gym::coach::{CallOutcome, CreatedKind, MessageState, Role, Thread};
use product_gym::coach_calls::TurnCalls;
use product_gym::ids::{MessageId, ThreadId};
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::ability::GymAbility;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::room::answer_reading::{AnswerReading, ReadLine, ReadStep};
use crate::coach::room::room_records::{Made, RoomRecords};
use crate::errors::{ReadError, Unreadable};

// Where an answer stands with the person who waits for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerStanding {
    // This phone runs its turn, though another device may have called it interrupted. What it did last is none until a call has run.
    Working(Option<GymAbility>),
    WorkingElsewhere,
    Whole,
    // It ended before all was said.
    CutShort,
    Declined,
    Failed,
    Stopped,
    Interrupted,
}

impl AnswerStanding {
    pub fn new(answer: &CoachMessage, mark: &TurnMark) -> AnswerStanding {
        let is_run_here = mark.names(answer.message().id());

        match answer.message().state() {
            MessageState::Running | MessageState::Interrupted if is_run_here => {
                let calls = answer.calls().unwrap_or_default();
                AnswerStanding::Working(AnswerReading::new(&calls).latest())
            }
            MessageState::Running => AnswerStanding::WorkingElsewhere,
            MessageState::Interrupted => AnswerStanding::Interrupted,
            MessageState::Completed if answer.is_truncated() => AnswerStanding::CutShort,
            MessageState::Completed => AnswerStanding::Whole,
            MessageState::Declined => AnswerStanding::Declined,
            MessageState::Failed => AnswerStanding::Failed,
            MessageState::Stopped => AnswerStanding::Stopped,
        }
    }

    pub fn is_working(self) -> bool {
        match self {
            AnswerStanding::Working(_) | AnswerStanding::WorkingElsewhere => true,
            AnswerStanding::Whole
            | AnswerStanding::CutShort
            | AnswerStanding::Declined
            | AnswerStanding::Failed
            | AnswerStanding::Stopped
            | AnswerStanding::Interrupted => false,
        }
    }
}

// An answer as the room draws it, with what stands under its words.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomAnswer<'c> {
    answer: &'c CoachMessage,
    standing: AnswerStanding,
    // None while it is being written.
    read: Option<ReadLine>,
    made: Vec<Made>,
    needs_account: bool,
}

impl RoomAnswer<'_> {
    pub fn message(&self) -> &CoachMessage {
        self.answer
    }

    pub fn standing(&self) -> AnswerStanding {
        self.standing
    }

    pub fn read(&self) -> Option<ReadLine> {
        self.read
    }

    // The proposals first, for they wait on the person.
    pub fn made(&self) -> &[Made] {
        &self.made
    }

    // Whether Coach was refused a call that only a person who is signed in may have.
    pub fn needs_account(&self) -> bool {
        self.needs_account
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RoomMessage<'c> {
    Question(&'c CoachMessage),
    Answer(RoomAnswer<'c>),
}

// A conversation at one moment, in the order it was said. It never changes, so a list reads it in windows.
#[derive(Clone, Debug)]
pub struct RoomConversation {
    // None where it is gone, and then nothing is said in it.
    thread: Option<Thread>,
    messages: Vec<CoachMessage>,
    mark: TurnMark,
    records: RoomRecords,
}

impl RoomConversation {
    // The order in which an answer shows what it made.
    const SHOWN: [CreatedKind; 5] = [
        CreatedKind::WorkoutProposal,
        CreatedKind::RoutineProposal,
        CreatedKind::Routine,
        CreatedKind::Note,
        CreatedKind::Movement,
    ];

    pub fn new(
        thread: Option<Thread>,
        messages: Vec<CoachMessage>,
        mark: TurnMark,
        records: RoomRecords,
    ) -> RoomConversation {
        RoomConversation {
            thread,
            messages,
            mark,
            records,
        }
    }

    pub fn thread(&self) -> Option<&Thread> {
        self.thread.as_ref()
    }

    // Whether all of the gym is here. Until it is, a conversation without a thread is not known to be gone, nor is a proposal that is not found.
    pub fn is_whole(&self) -> bool {
        self.records.is_whole()
    }

    pub fn count(&self) -> usize {
        self.messages.len()
    }

    pub fn place(&self, message: &MessageId) -> Option<usize> {
        self.messages.iter().position(|held| held.message().id() == message)
    }

    // The messages from a place on, as many as asked for or as there are.
    pub fn window(&self, first: usize, count: usize) -> Result<Vec<RoomMessage<'_>>, Unreadable> {
        let messages = self.messages.iter().skip(first).take(count);

        messages.map(|message| self.shown(message)).collect()
    }

    // What Coach read for an answer, call by call. None where there is no such answer, or its calls cannot be read.
    pub fn steps(&self, answer: &MessageId) -> Result<Option<Vec<ReadStep>>, Unreadable> {
        let mut messages = self.messages.iter();
        let answer = messages.find(|held| held.is_answer() && held.message().id() == answer);
        let Some(calls) = answer.and_then(CoachMessage::calls) else {
            return Ok(None);
        };

        AnswerReading::new(&calls).steps(&self.records).map(Some)
    }

    // What a person reports of an answer, with the question that it was given to. None where there is no such answer.
    pub fn report(&self, answer: &MessageId, words: &str) -> Option<AnswerReport> {
        let (before, from_it) = self.messages.split_at(self.place(answer)?);
        let answer = from_it.first().filter(|held| held.is_answer())?;
        let question = before.iter().rfind(|held| !held.is_answer());

        Some(AnswerReport::new(
            words,
            question.map_or("", |question| question.message().text()),
            question.is_some_and(|question| !question.pictures().is_empty()),
            answer.message().text(),
        ))
    }

    fn shown<'c>(&'c self, message: &'c CoachMessage) -> Result<RoomMessage<'c>, Unreadable> {
        match message.message().role() {
            Role::Lifter => return Ok(RoomMessage::Question(message)),
            Role::Coach => {}
        }

        let calls = message.calls().unwrap_or_default();
        let standing = AnswerStanding::new(message, &self.mark);
        let read = match standing.is_working() {
            true => None,
            false => AnswerReading::new(&calls).line(),
        };
        let mut outcomes = calls.all().iter().map(|call| call.outcome());

        Ok(RoomMessage::Answer(RoomAnswer {
            answer: message,
            standing,
            read,
            needs_account: outcomes.any(|outcome| outcome == CallOutcome::SeatRequired),
            made: self.made(&calls)?,
        }))
    }

    fn made(&self, calls: &TurnCalls) -> Result<Vec<Made>, Unreadable> {
        let receipt = calls.receipt();

        let mut shown = Vec::new();
        for kind in RoomConversation::SHOWN {
            for created in receipt.results().iter().filter(|created| created.kind() == kind) {
                shown.extend(self.records.made(created)?);
            }
        }
        Ok(shown)
    }
}

// A conversation as the phone draws it at a moment, with whose it is.
#[derive(Clone)]
pub struct ReadConversation<'s> {
    thread: ThreadId,
    seeds: &'s Seeds,
    now: EpochMillis,
}

impl<'s> ReadConversation<'s> {
    pub fn new(thread: ThreadId, seeds: &'s Seeds, now: EpochMillis) -> ReadConversation<'s> {
        ReadConversation { thread, seeds, now }
    }

    fn conversation(&self, store: &mut LentStore<'_, '_>) -> Result<RoomConversation, ReadError> {
        let records = RoomRecords::read(store, self.seeds, self.now)?;
        let mut threads = records.threads()?;
        threads.retain(|thread| thread.id() == &self.thread);
        let thread = threads.pop();

        let mut said = records.said()?;
        said.retain(|said| thread.is_some() && said.thread() == &self.thread);
        let messages = records.messages(&said)?;

        let mark = CoachReading::new(store)?.mark()?;
        Ok(RoomConversation::new(thread, messages, mark, records))
    }
}

impl ReadingFunction for ReadConversation<'_> {
    type Answer = Result<Held<RoomConversation>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let conversation = self.conversation(store);

        ReadError::answered(conversation.map(|shown| Held::new(binding, shown)))
    }
}
