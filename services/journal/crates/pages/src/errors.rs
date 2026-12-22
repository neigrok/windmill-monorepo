use std::error::Error;
use std::fmt;

use crate::claim::ClaimId;
use crate::clock::{ClockPair, DocumentStamp, EpochMillis};
use crate::document::{Body, Rating};

// Why a value stands outside its bounds. A person's rating is never repeated, since these reach logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueError {
    DayForm { text: String },
    DayAbsent { text: String },
    Rating,
    StampMillis { millis: i64 },
    StampCounter { counter: i64 },
    Actor { actor: String },
    ActorAbsent { millis: u64, counter: u32 },
    ClaimIdLength { bytes: usize },
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValueError::DayForm { text } => {
                write!(
                    formatter,
                    "a day is written as 2026-01-31, and {text:?} is not"
                )
            }
            ValueError::DayAbsent { text } => {
                write!(
                    formatter,
                    "the calendar from 0001-01-01 to 9999-12-31 has no day {text}"
                )
            }
            ValueError::Rating => write!(
                formatter,
                "a rating is a whole number from 0 to {}, and this one is not",
                Rating::MAX
            ),
            ValueError::StampMillis { millis } => write!(
                formatter,
                "a content stamp's milliseconds are 0 to {}, and {millis} is not",
                ClockPair::MAX_MILLIS
            ),
            ValueError::StampCounter { counter } => write!(
                formatter,
                "a content stamp's counter is 0 to {}, and {counter} is not",
                u32::MAX
            ),
            ValueError::Actor { actor } => write!(
                formatter,
                "a content stamp's actor is up to {} bytes of printable ASCII, and {actor:?} is not",
                DocumentStamp::MAX_ACTOR_BYTES
            ),
            ValueError::ActorAbsent { millis, counter } => write!(
                formatter,
                "only the unset content stamp names no actor, and {millis}:{counter} is set"
            ),
            ValueError::ClaimIdLength { bytes } => write!(
                formatter,
                "a claim's id is 1 to {} bytes, and this one is {bytes}",
                ClaimId::MAX_BYTES
            ),
        }
    }
}

impl Error for ValueError {}

// A body past its bound, one brought or one joined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyTooLong {
    bytes: usize,
}

impl BodyTooLong {
    pub fn new(bytes: usize) -> BodyTooLong {
        BodyTooLong { bytes }
    }
}

impl fmt::Display for BodyTooLong {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a page's body is up to {} bytes, and this one is {}",
            Body::MAX_BYTES,
            self.bytes
        )
    }
}

impl Error for BodyTooLong {}

// The last content stamp there is stands already, or the time lies past it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockExhausted {
    latest: ClockPair,
    now: EpochMillis,
}

impl ClockExhausted {
    pub fn new(latest: ClockPair, now: EpochMillis) -> ClockExhausted {
        ClockExhausted { latest, now }
    }
}

impl fmt::Display for ClockExhausted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "no content stamp follows {}:{} at {}, since its milliseconds end at {}",
            self.latest.millis(),
            self.latest.counter(),
            self.now.millis(),
            ClockPair::MAX_MILLIS
        )
    }
}

impl Error for ClockExhausted {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimRefusal {
    BodyTooLong(BodyTooLong),
    ClockExhausted(ClockExhausted),
}

impl fmt::Display for ClaimRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClaimRefusal::BodyTooLong(error) => error.fmt(formatter),
            ClaimRefusal::ClockExhausted(error) => error.fmt(formatter),
        }
    }
}

impl Error for ClaimRefusal {}

impl From<BodyTooLong> for ClaimRefusal {
    fn from(error: BodyTooLong) -> ClaimRefusal {
        ClaimRefusal::BodyTooLong(error)
    }
}

impl From<ClockExhausted> for ClaimRefusal {
    fn from(error: ClockExhausted) -> ClaimRefusal {
        ClaimRefusal::ClockExhausted(error)
    }
}
