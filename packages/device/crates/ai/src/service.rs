use std::fmt;
use std::sync::Arc;

use crate::ids::{CallId, PictureId};
use crate::refusals::{CallFailure, CallRefusal, PassRefusal};
use crate::words::{WordedJson, Words};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaType {
    Jpeg,
    Png,
}

impl MediaType {
    pub fn name(self) -> &'static str {
        match self {
            MediaType::Jpeg => "image/jpeg",
            MediaType::Png => "image/png",
        }
    }
}

// A picture that goes to the service beside a question.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    id: PictureId,
    media_type: MediaType,
    bytes: Arc<[u8]>,
}

impl Picture {
    pub fn new(id: PictureId, media_type: MediaType, bytes: Arc<[u8]>) -> Picture {
        Picture {
            id,
            media_type,
            bytes,
        }
    }

    pub fn id(&self) -> &PictureId {
        &self.id
    }

    pub fn media_type(&self) -> MediaType {
        self.media_type
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.bytes.len();
        write!(formatter, "Picture({:?}, {length} bytes)", self.media_type)
    }
}

// What is to be asked, by whoever holds the network and the pass. The two that carry what a person wrote are made in this crate alone, for a sending the person let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask<'a> {
    // One that is held serves, unless it has less than a minute left or was refused as expired.
    Pass {
        is_renewed: bool,
    },
    Picture(LeavingPicture<'a>),
    Words(LeavingWords<'a>),
    // The answer of a call that was made, from after an event on. It carries no word.
    Answer {
        call: &'a CallId,
        after: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeavingPicture<'a>(&'a Picture);

impl<'a> LeavingPicture<'a> {
    pub(crate) fn new(picture: &'a Picture) -> LeavingPicture<'a> {
        LeavingPicture(picture)
    }

    pub fn picture(&self) -> &'a Picture {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeavingWords<'a> {
    call: &'a CallId,
    body: &'a Words,
}

impl<'a> LeavingWords<'a> {
    pub(crate) fn new(call: &'a CallId, body: &'a Words) -> LeavingWords<'a> {
        LeavingWords { call, body }
    }

    pub fn call(&self) -> &'a CallId {
        self.call
    }

    pub fn body(&self) -> &'a Words {
        self.body
    }
}

// What came of an ask.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceHeard {
    PassReady,
    PassRefused(PassRefusal),
    PictureKept,
    Event(ServiceEvent),
    Refused(CallRefusal),
    // No connection, a stream that ended before its last event, or an answer that is not the service's own. It proves nothing.
    Lost,
    // The service's own answer, which breaks the wire's rules.
    Unreadable,
}

// One event of an answer. They count from one, and an answer asked for again begins after one of them.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceEvent {
    id: u64,
    said: Said,
}

impl ServiceEvent {
    pub fn new(id: u64, said: Said) -> ServiceEvent {
        ServiceEvent { id, said }
    }

    pub(crate) fn into_parts(self) -> (u64, Said) {
        (self.id, self.said)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Started,
    Text(Words),
    // The model is about to call an ability. It promises nothing until the answer has ended.
    Calling,
    Ended(AnswerEnd),
    Failed(CallFailure),
}

// How the answer ended, with the model's message whole.
#[derive(Clone, Debug, PartialEq)]
pub struct AnswerEnd {
    stop: Stop,
    message: WordedJson,
}

impl AnswerEnd {
    pub fn new(stop: Stop, message: WordedJson) -> AnswerEnd {
        AnswerEnd { stop, message }
    }

    pub fn stop(&self) -> Stop {
        self.stop
    }

    pub fn into_message(self) -> WordedJson {
        self.message
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Completed,
    ToolCalls,
    // The answer reached the most it may hold.
    Truncated,
    // The provider would not answer.
    Declined,
}

impl Stop {
    pub fn new(name: &str) -> Option<Stop> {
        match name {
            "completed" => Some(Stop::Completed),
            "tool_calls" => Some(Stop::ToolCalls),
            "truncated" => Some(Stop::Truncated),
            "declined" => Some(Stop::Declined),
            _ => None,
        }
    }
}
