use serde::Serialize;

use crate::protocol::TransportRefusal;
use crate::wire::WireText;

// Where one request's answers are held, from when each is made until its client has read the last of them.
pub trait AnswerRoom: Send {
    // Holds `bytes` in place of what it held, or says why it has no room; asked before so much is written.
    fn hold(&mut self, bytes: usize) -> Result<(), TransportRefusal>;
}

// One request's answers as its client reads them: a message's alone or a batch's in an array, each held, then written.
pub struct Answers<'r, R> {
    room: &'r mut R,
    batch: bool,
    text: WireText,
}

impl<'r, R: AnswerRoom> Answers<'r, R> {
    pub fn message(room: &'r mut R) -> Answers<'r, R> {
        Answers {
            room,
            batch: false,
            text: WireText::default(),
        }
    }

    pub fn batch(room: &'r mut R) -> Answers<'r, R> {
        Answers {
            room,
            batch: true,
            text: WireText::default(),
        }
    }

    pub fn add<T: Serialize>(&mut self, answer: &T) -> Result<(), TransportRefusal> {
        if !self.batch {
            self.room.hold(WireText::length(answer))?;
            self.text = WireText::new(answer);
            return Ok(());
        }

        let mark = match self.text.is_empty() {
            true => '[',
            false => ',',
        };
        let closed = self.text.len() + mark.len_utf8() + WireText::length(answer) + ']'.len_utf8();
        self.room.hold(closed)?;

        self.text.reserve(closed);
        self.text.push_mark(mark);
        self.text.push(answer);
        Ok(())
    }

    // The body they are sent as, none where nothing was answered.
    pub fn into_body(mut self) -> Option<WireText> {
        if self.text.is_empty() {
            return None;
        }

        if self.batch {
            self.text.push_mark(']');
        }
        Some(self.text)
    }
}
