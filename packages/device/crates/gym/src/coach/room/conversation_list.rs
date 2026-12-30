use std::cmp::Reverse;
use std::collections::BTreeMap;

use device_coach::asked::{ChatDraft, ChatRow};
use device_coach::end::AnswerStanding;
use device_kit::acts::Held;
use product_gym::coach::{Created, CreatedKind, Thread};
use product_gym::ids::ThreadId;
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::records::chat::Chat;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::room::answer_reading::AnswerReading;
use crate::coach::room::room_records::{Made, RoomRecords, Said};
use crate::errors::{ReadError, Unreadable};
use crate::proposals::board::ProposalCard;

// What a conversation came to, by the first of these that holds.
#[derive(Clone, Debug, PartialEq)]
pub enum ComesTo {
    Answering,
    // Its last answer was cut off or failed.
    Interrupted,
    Stopped,
    // Something is typed there and not sent.
    Draft,
    Proposal(Box<ProposalCard>),
    // How many Coach made that still stand.
    Routines(usize),
    Words,
}

// A conversation as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ConversationRow {
    thread: Thread,
    // None where nothing was said in it yet.
    last_said_at: Option<EpochMillis>,
    comes_to: ComesTo,
}

impl ConversationRow {
    pub fn thread(&self) -> &Thread {
        &self.thread
    }

    pub fn last_said_at(&self) -> Option<EpochMillis> {
        self.last_said_at
    }

    pub fn comes_to(&self) -> &ComesTo {
        &self.comes_to
    }
}

// The conversations at one moment, the last one spoken in first. The words of one are read as a window asks for its row.
#[derive(Clone)]
pub struct ConversationList {
    threads: Vec<Thread>,
    said: BTreeMap<ThreadId, Vec<Said>>,
    chats: BTreeMap<String, ChatRow>,
    mark: TurnMark,
    records: RoomRecords,
}

impl ConversationList {
    pub fn new(
        mut threads: Vec<Thread>,
        messages: Vec<Said>,
        chats: BTreeMap<String, ChatRow>,
        mark: TurnMark,
        records: RoomRecords,
    ) -> ConversationList {
        let mut said: BTreeMap<ThreadId, Vec<Said>> = BTreeMap::new();
        for message in messages {
            said.entry(message.thread().clone()).or_default().push(message);
        }
        threads.sort_by_cached_key(|thread| {
            let last = said.get(thread.id()).and_then(|said| ConversationList::last(said));
            Reverse((last, thread.id().clone()))
        });

        ConversationList {
            threads,
            said,
            chats,
            mark,
            records,
        }
    }

    // Whether every conversation is here. Until it is, a list without any is not known to have none.
    pub fn is_whole(&self) -> bool {
        self.records.is_whole()
    }

    pub fn count(&self) -> usize {
        self.threads.len()
    }

    pub fn place(&self, thread: &ThreadId) -> Option<usize> {
        self.threads.iter().position(|held| held.id() == thread)
    }

    // What is typed for a conversation that has not begun.
    pub fn unsent(&self) -> Option<&ChatDraft> {
        self.chats.get(&Chat::New.row_key()).and_then(|chat| chat.drafts().next())
    }

    // The rows from a place on, as many as asked for or as there are.
    pub fn window(&self, first: usize, count: usize) -> Result<Vec<ConversationRow>, Unreadable> {
        let threads = self.threads.iter().skip(first).take(count);

        threads.map(|thread| self.row(thread)).collect()
    }

    fn row(&self, thread: &Thread) -> Result<ConversationRow, Unreadable> {
        let said = self.said.get(thread.id()).map(Vec::as_slice).unwrap_or_default();

        let mut answers = self.records.messages(said)?;
        answers.retain(CoachMessage::is_answer);

        Ok(ConversationRow {
            thread: thread.clone(),
            last_said_at: ConversationList::last(said),
            comes_to: self.comes_to(thread, &answers)?,
        })
    }

    fn comes_to(&self, thread: &Thread, answers: &[CoachMessage]) -> Result<ComesTo, Unreadable> {
        match answers.last().map(|answer| AnswerReading::standing(answer, &self.mark)) {
            Some(AnswerStanding::Working(_) | AnswerStanding::WorkingElsewhere) => {
                return Ok(ComesTo::Answering);
            }
            Some(AnswerStanding::Failed | AnswerStanding::Interrupted) => {
                return Ok(ComesTo::Interrupted);
            }
            Some(AnswerStanding::Stopped) => return Ok(ComesTo::Stopped),
            Some(AnswerStanding::Whole | AnswerStanding::CutShort | AnswerStanding::Declined)
            | None => {}
        }
        if self.chats.contains_key(&Chat::In(thread.id().clone()).row_key()) {
            return Ok(ComesTo::Draft);
        }

        let calls = answers.iter().filter_map(CoachMessage::calls);
        let created: Vec<Created> =
            calls.flat_map(|calls| calls.receipt().results().to_vec()).collect();
        for kind in [CreatedKind::RoutineProposal, CreatedKind::WorkoutProposal] {
            let last = created.iter().rfind(|created| created.kind() == kind);
            let made = last.map(|created| self.records.made(created)).transpose()?.flatten();
            if let Some(Made::Proposal(card)) = made {
                return Ok(ComesTo::Proposal(card));
            }
        }

        let mut routine_count = 0;
        for routine in created.iter().filter(|created| created.kind() == CreatedKind::Routine) {
            routine_count += usize::from(self.records.made(routine)?.is_some());
        }
        match routine_count {
            0 => Ok(ComesTo::Words),
            count => Ok(ComesTo::Routines(count)),
        }
    }

    fn last(said: &[Said]) -> Option<EpochMillis> {
        said.iter().map(|said| said.at()).max()
    }
}

// Every conversation as the phone draws it at a moment, with whose they are.
#[derive(Clone)]
pub struct ReadConversations<'s> {
    seeds: &'s Seeds,
    now: EpochMillis,
}

impl<'s> ReadConversations<'s> {
    pub fn new(seeds: &'s Seeds, now: EpochMillis) -> ReadConversations<'s> {
        ReadConversations { seeds, now }
    }

    fn list(&self, store: &mut LentStore<'_, '_>) -> Result<ConversationList, ReadError> {
        let records = RoomRecords::read(store, self.seeds, self.now)?;
        let threads = records.threads()?;
        let said = records.said()?;

        let mut reading = CoachReading::new(store)?;
        let chats = reading.chat_rows()?;
        let mark = reading.mark()?;
        Ok(ConversationList::new(threads, said, chats, mark, records))
    }
}

impl ReadingFunction for ReadConversations<'_> {
    type Answer = Result<Held<ConversationList>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let list = self.list(store);

        ReadError::answered(list.map(|list| Held::new(binding, list)))
    }
}
