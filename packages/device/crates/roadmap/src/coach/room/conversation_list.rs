use std::collections::{BTreeMap, BTreeSet};

use device_kit::acts::Held;
use product_roadmap::ids::{StepId, ThreadId, TreeId};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::history::HistoryRow;
use crate::coach::room::names::{RoomNames, Subject};
use crate::drawn::RoadmapScope;
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// A conversation as the list of them shows it.
#[derive(Clone, PartialEq)]
pub struct ListedConversation {
    row: HistoryRow,
    subject: Subject,
    // This phone runs a turn in it, and until that is over it cannot be deleted.
    is_answering: bool,
}

impl ListedConversation {
    pub fn row(&self) -> &HistoryRow {
        &self.row
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn is_answering(&self) -> bool {
        self.is_answering
    }
}

// The conversations at one moment: those about the roadmap that stands open, then the others, each the last one spoken in first.
#[derive(Clone)]
pub struct ConversationList {
    conversations: Vec<ListedConversation>,
    current: usize,
    is_whole: bool,
}

impl ConversationList {
    // Whether every conversation is here. Until it is, a list without any is not known to have none.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn count(&self) -> usize {
        self.conversations.len()
    }

    // How many of them, from the first on, are about the roadmap that stands open.
    pub fn current(&self) -> usize {
        self.current
    }

    pub fn place(&self, thread: &ThreadId) -> Option<usize> {
        self.conversations.iter().position(|held| held.row.thread().id() == thread)
    }

    // The conversations from a place on, as many as asked for or as there are.
    pub fn window(&self, first: usize, count: usize) -> Vec<&ListedConversation> {
        self.conversations.iter().skip(first).take(count).collect()
    }
}

// Every conversation as the phone draws it at a moment, with whose they are.
#[derive(Clone)]
pub struct ReadConversations {
    current: Option<TreeId>,
    only: Option<TreeId>,
}

impl ReadConversations {
    // Beside the roadmap that stands open, where one does.
    pub fn new(current: Option<TreeId>) -> ReadConversations {
        ReadConversations {
            current,
            only: None,
        }
    }

    // Those alone that are about one roadmap.
    pub fn with_only(self, only: Option<TreeId>) -> ReadConversations {
        ReadConversations { only, ..self }
    }

    fn list(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<ConversationList, ReadingError> {
        let mut coach = CoachReading::new(reading);
        let history = coach.history(self.current)?;
        let mut answering: BTreeSet<ThreadId> = BTreeSet::new();
        for mark in coach.marks()? {
            let message = coach.message(mark.message())?;
            answering.extend(message.and_then(|message| message.thread().cloned()));
        }

        let is_asked = |row: &&HistoryRow| self.only.is_none() || row.thread().tree() == self.only;
        let current = history.current().iter().filter(is_asked).count();
        let rows = history.current().iter().chain(history.other()).filter(is_asked);
        let rows: Vec<&HistoryRow> = rows.collect();

        let mut asked: BTreeMap<TreeId, BTreeSet<StepId>> = BTreeMap::new();
        for thread in rows.iter().map(|row| row.thread()) {
            if let Some(tree) = thread.tree() {
                asked.entry(tree).or_default().extend(thread.step().cloned());
            }
        }
        let names = RoomNames::read(reading, &asked)?;

        let conversations = rows.into_iter().map(|row| ListedConversation {
            row: row.clone(),
            subject: names.subject(row.thread(), row.is_of_new_step()),
            is_answering: answering.contains(row.thread().id()),
        });
        Ok(ConversationList {
            conversations: conversations.collect(),
            current,
            is_whole: reading.is_whole(RoadmapScope::Account)?,
        })
    }
}

impl ReadingFunction for ReadConversations {
    type Answer = Result<Held<ConversationList>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let list = RoadmapReading::new(store).and_then(|mut reading| {
            let list = self.list(&mut reading)?;
            Ok(Held::new(reading.binding().cloned(), list))
        });

        ReadingError::answered(list)
    }
}
