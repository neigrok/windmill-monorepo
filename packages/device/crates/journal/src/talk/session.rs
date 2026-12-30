use std::mem;

use device_ai::ids::CallId;
use device_ai::words::Words;
use device_kit::day::EpochMillis;
use product_journal::document::Document;

use crate::talk::mark::MarkedSession;
use crate::talk::passage::SpokenWords;
use crate::talk::pause_rule::{Energy, PauseRule};

#[derive(Debug)]
struct Turn {
    number: u64,
    words: Words,
    is_settled: bool,
}

// What the store holds of a session, and which of its turns are in that.
#[derive(Clone, Debug, Default)]
pub struct StoredPart {
    words: Words,
    turns: Vec<u64>,
    has_last_words: bool,
}

// One call of a take, from its door to its last message.
#[derive(Debug)]
pub struct Session {
    call: CallId,
    heard_at: EpochMillis,
    is_door_open: bool,
    has_started: bool,
    is_lost: bool,
    // It gave its last message or its result, or nobody waits for them any more.
    is_answered: bool,
    // What was heard of it stands as it came, settled or not.
    is_taken_as_heard: bool,
    // In the order of their numbers, which need not follow one another.
    turns: Vec<Turn>,
    // All its words at once, in the place of its turns.
    last_words: Option<Words>,
    stored: StoredPart,
    pauses: PauseRule,
    commits: usize,
}

impl Session {
    pub fn new(call: CallId, opened_at: EpochMillis) -> Session {
        Session {
            call,
            heard_at: opened_at,
            is_door_open: true,
            has_started: false,
            is_lost: false,
            is_answered: false,
            is_taken_as_heard: false,
            turns: Vec::new(),
            last_words: None,
            stored: StoredPart::default(),
            pauses: PauseRule::default(),
            commits: 0,
        }
    }

    pub fn call(&self) -> &CallId {
        &self.call
    }

    pub fn is_door_open(&self) -> bool {
        self.is_door_open
    }

    pub fn has_started(&self) -> bool {
        self.has_started
    }

    pub fn is_answered(&self) -> bool {
        self.is_answered
    }

    pub fn commits(&self) -> usize {
        self.commits
    }

    // Whether a message of it is still listened to.
    pub fn is_heard(&self) -> bool {
        !self.is_lost && self.last_words.is_none()
    }

    // Whether it was heard to its own end.
    pub fn is_whole(&self) -> bool {
        self.has_started && self.is_answered && !self.is_lost
    }

    pub fn turns_with_words(&self) -> usize {
        self.turns.iter().filter(|turn| Document::is_writing(turn.words.as_str())).count()
    }

    pub fn hear_at(&mut self, at: EpochMillis) {
        self.heard_at = at;
    }

    pub fn start(&mut self) {
        self.has_started = true;
    }

    // By the service, or because it was never reached.
    pub fn find_door_shut(&mut self) {
        self.is_door_open = false;
    }

    pub fn open_door(&mut self) {
        self.is_door_open = true;
    }

    pub fn lose(&mut self) {
        self.is_lost = true;
        self.is_door_open = false;
    }

    // Nothing more is asked of it.
    pub fn give_up(&mut self) {
        self.is_answered = true;
        self.is_door_open = false;
    }

    pub fn take_as_heard(&mut self) {
        self.is_taken_as_heard = true;
    }

    // More of a turn's words. One that is settled takes no more.
    pub fn add(&mut self, number: u64, more: Words) {
        match self.turns.iter_mut().find(|turn| turn.number == number) {
            Some(turn) if turn.is_settled => {}
            Some(turn) => turn.words.push(&more),
            None => self.begin(Turn {
                number,
                words: more,
                is_settled: false,
            }),
        }
    }

    pub fn settle(&mut self, number: u64, words: Words) {
        let settled = Turn {
            number,
            words,
            is_settled: true,
        };

        match self.turns.iter_mut().find(|turn| turn.number == number) {
            Some(turn) => *turn = settled,
            None => self.begin(settled),
        }
    }

    fn begin(&mut self, turn: Turn) {
        let place = self.turns.partition_point(|earlier| earlier.number < turn.number);
        self.turns.insert(place, turn);
    }

    pub fn end_with(&mut self, words: Words) {
        self.last_words = Some(words);
        self.is_answered = true;
        self.stored.has_last_words = false;
    }

    // Its part stays as it is stored, since the page has no room for its last words.
    pub fn end_as_stored(&mut self) {
        self.last_words = Some(self.stored.words.clone());
        self.stored.has_last_words = true;
    }

    // Whether the service is to settle what it heard until this frame.
    pub fn commits_after(&mut self, energy: Energy) -> bool {
        let commits = self.pauses.commits_after(energy);
        if commits {
            self.commits += 1;
        }
        commits
    }

    // Its part as a save writes it.
    pub fn words(&self) -> Vec<SpokenWords> {
        if let Some(words) = &self.last_words {
            return vec![SpokenWords::new(words.clone(), true)];
        }

        let turns = self.turns.iter().map(|turn| {
            let is_settled = turn.is_settled || self.is_taken_as_heard;
            SpokenWords::new(turn.words.clone(), is_settled)
        });
        turns.collect()
    }

    // Its part as the page shows it, where only what the store holds is settled.
    pub fn shown_words(&self) -> Vec<SpokenWords> {
        if let Some(words) = &self.last_words {
            return vec![SpokenWords::new(words.clone(), self.stored.has_last_words)];
        }

        let turns = self.turns.iter().map(|turn| {
            let is_stored = turn.is_settled && self.stored.turns.contains(&turn.number);
            SpokenWords::new(turn.words.clone(), is_stored || self.is_taken_as_heard)
        });
        turns.collect()
    }

    // Its part on a page that has no room for more.
    pub fn words_on_full_page(&self) -> Vec<SpokenWords> {
        match self.last_words {
            Some(_) => self.words(),
            None => vec![SpokenWords::new(self.stored.words.clone(), true)],
        }
    }

    pub fn marked(&self) -> MarkedSession {
        MarkedSession::new(self.call.clone(), &self.stored.words, self.heard_at)
    }

    // A save writes this much of it. What was stored before is given back, for a save that comes to nothing.
    pub fn store(&mut self, words: Words) -> StoredPart {
        let settled = self.turns.iter().filter(|turn| turn.is_settled);
        let stored = StoredPart {
            words,
            turns: settled.map(|turn| turn.number).collect(),
            has_last_words: self.last_words.is_some(),
        };

        mem::replace(&mut self.stored, stored)
    }

    pub fn restore(&mut self, stored: StoredPart) {
        self.stored = stored;
    }
}
