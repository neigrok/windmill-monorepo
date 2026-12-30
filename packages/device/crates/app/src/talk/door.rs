use std::collections::VecDeque;
use std::fmt;

use device_ai::ids::CallId;
use device_ai::wire::live::LiveReader;

use crate::talk::orders::{RequestNumber, TalkOrder};

enum Sending {
    Sound(Vec<u8>),
    Word(&'static str),
}

// One session of the door to live words as a phone holds it: what it says is read here, and what goes to it leaves one by one, each once the one before has left the phone. So whatever still waits can be taken back.
pub struct LiveDoor {
    number: RequestNumber,
    call: CallId,
    pub reader: LiveReader,
    // The service let the pass of the first try expire.
    has_new_pass: bool,
    asked_at: u64,
    waiting: VecDeque<Sending>,
    // Since when the last that was given out is on its way.
    leaving_since: Option<u64>,
}

impl LiveDoor {
    // A phone gives up a connection that takes nothing for so long.
    pub const LONGEST_LEAVING: u64 = 2_000;

    pub fn new(number: RequestNumber, call: CallId, asked_at: u64) -> LiveDoor {
        LiveDoor {
            number,
            reader: LiveReader::new(call.clone()),
            call,
            has_new_pass: false,
            asked_at,
            waiting: VecDeque::new(),
            leaving_since: None,
        }
    }

    pub fn number(&self) -> RequestNumber {
        self.number
    }

    pub fn call(&self) -> &CallId {
        &self.call
    }

    pub fn asked_at(&self) -> u64 {
        self.asked_at
    }

    pub fn has_new_pass(&self) -> bool {
        self.has_new_pass
    }

    // Asked for once more, under another pass.
    pub fn ask_again(&mut self, number: RequestNumber) {
        self.number = number;
        self.has_new_pass = true;
    }

    pub fn send_sound(&mut self, sound: Vec<u8>) {
        self.waiting.push_back(Sending::Sound(sound));
    }

    pub fn send_word(&mut self, word: &'static str) {
        self.waiting.push_back(Sending::Word(word));
    }

    // Nothing that still waits goes out, but for the end.
    pub fn take_back(&mut self) {
        self.waiting.retain(|sending| match sending {
            Sending::Sound(_) => false,
            Sending::Word(word) => *word == LiveReader::END,
        });
    }

    pub fn hear_sent(&mut self) {
        self.leaving_since = None;
    }

    // What leaves now, or none while the one before it is on its way.
    pub fn next(&mut self, now: u64) -> Option<TalkOrder> {
        if self.leaving_since.is_some() {
            return None;
        }

        let number = self.number;
        let next = self.waiting.pop_front()?;
        self.leaving_since = Some(now);
        Some(match next {
            Sending::Sound(sound) => TalkOrder::SendSound { number, sound },
            Sending::Word(word) => TalkOrder::SendWord { number, word },
        })
    }

    // When the connection is taken for dead, unless what is on its way leaves before.
    pub fn given_up_at(&self) -> Option<u64> {
        self.leaving_since.map(|since| since + LiveDoor::LONGEST_LEAVING)
    }
}

// What waits in it is a person's voice.
impl fmt::Debug for LiveDoor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "LiveDoor({} waiting)", self.waiting.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door() -> LiveDoor {
        let call = CallId::new("abcdefghijklmnopqrstuv").unwrap();
        LiveDoor::new(RequestNumber::new(1), call, 0)
    }

    #[test]
    fn a_slow_connection_is_given_one_thing_at_a_time_and_given_up_when_it_takes_nothing() {
        let mut door = door();
        let told = |order: Option<TalkOrder>| order.map(|order| format!("{order:?}"));
        door.send_sound(vec![0; 4]);
        door.send_word(LiveReader::COMMIT);

        let first = told(door.next(100));
        let second = told(door.next(1_900));
        assert_eq!(first.as_deref(), Some("SendSound(1, 4 bytes)"));
        assert_eq!(second, None);
        assert_eq!(door.given_up_at(), Some(2_100));

        door.hear_sent();
        assert_eq!(door.given_up_at(), None);
        let second = told(door.next(2_000));
        assert_eq!(second, Some(format!("SendWord(1, {})", LiveReader::COMMIT)));
        assert_eq!(door.given_up_at(), Some(4_000));
    }

    #[test]
    fn what_was_taken_back_never_leaves_and_the_end_goes_after_what_had_left() {
        let mut door = door();
        door.send_sound(vec![1; 4]);
        door.send_sound(vec![2; 4]);
        door.send_word(LiveReader::COMMIT);
        assert!(door.next(0).is_some());

        door.take_back();
        door.send_word(LiveReader::END);
        door.take_back();
        assert_eq!(door.next(100), None);

        door.hear_sent();
        let end = TalkOrder::SendWord {
            number: RequestNumber::new(1),
            word: LiveReader::END,
        };
        assert_eq!(door.next(200), Some(end));
        door.hear_sent();
        assert_eq!(door.next(300), None);
        assert_eq!(format!("{door:?}"), "LiveDoor(0 waiting)");
    }
}
