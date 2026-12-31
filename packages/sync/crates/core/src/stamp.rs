use std::fmt;

use crate::errors::{DecimalError, StampError};
use crate::jcs::Canonical;
use crate::json::{CanonicalWalk, Json};
use crate::number::{self, Number};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    ms: u64,
    counter: u32,
    actor: Actor,
}

impl Stamp {
    pub const UNSET: Self = Self {
        ms: 0,
        counter: 0,
        actor: Actor::EMPTY,
    };

    pub fn new(ms: u64, counter: u32, actor: Actor) -> Result<Self, StampError> {
        if ms > Number::MAX_SAFE_COUNT {
            return Err(StampError::MsBeyondSafe {
                ms: ms.to_string().into(),
            });
        }

        Ok(Self { ms, counter, actor })
    }

    pub fn parse(text: &str) -> Result<Self, StampError> {
        if text == "0:0:" {
            return Ok(Self::UNSET);
        }

        // A row holds three of these and more, so its two colons are found byte by byte, which is quicker over so short a text than a search.
        let mut colons = text.bytes().enumerate().filter(|(_, byte)| *byte == b':');
        let Some((ms_end, _)) = colons.next() else {
            return Err(StampError::Colons);
        };
        let Some((counter_end, _)) = colons.next() else {
            return Err(StampError::Colons);
        };
        let ms_text = &text[..ms_end];
        let counter_text = &text[ms_end + 1..counter_end];
        let actor_text = &text[counter_end + 1..];

        let ms = match number::plain_decimal(ms_text) {
            Ok(ms) => ms,
            Err(DecimalError::NotPlainDecimal) => {
                return Err(StampError::MsNotDecimal);
            }
            Err(DecimalError::BeyondU64) => {
                return Err(StampError::MsBeyondSafe { ms: ms_text.into() });
            }
        };
        let counter = match number::plain_decimal(counter_text).map(u32::try_from) {
            Ok(Ok(counter)) => counter,
            Err(DecimalError::NotPlainDecimal) => {
                return Err(StampError::CounterNotDecimal);
            }
            Err(DecimalError::BeyondU64) | Ok(Err(_)) => {
                let counter = counter_text.into();
                return Err(StampError::CounterBeyond { counter });
            }
        };
        let actor = Actor::new(actor_text)?;

        Self::new(ms, counter, actor)
    }

    // A stamp where a canonical text goes on with one.
    pub fn read(text: &mut CanonicalWalk<'_>) -> Option<Self> {
        Self::parse(text.plain_text()?).ok()
    }

    // A stamp as JSON carries it: its text.
    pub fn decode(value: &Json) -> Result<Self, StampError> {
        let Some(text) = value.as_str() else {
            return Err(StampError::NotText(value.kind()));
        };

        Self::parse(text)
    }

    pub fn to_json(&self) -> Json {
        Json::String(self.to_string().into())
    }

    // The stamp's text as a canonical string: digits, colons and the escaped actor.
    pub fn write(&self, out: &mut String) {
        out.push('"');
        Number::write_count(self.ms, out);
        out.push(':');
        Number::write_count(u64::from(self.counter), out);
        out.push(':');
        Canonical::write_escaped(self.actor.as_str(), out);
        out.push('"');
    }

    pub fn ms(&self) -> u64 {
        self.ms
    }

    pub fn counter(&self) -> u32 {
        self.counter
    }

    pub fn actor(&self) -> &Actor {
        &self.actor
    }

    pub fn is_unset(&self) -> bool {
        *self == Self::UNSET
    }

    // The same position in time, stamped by another actor.
    pub fn with_actor(self, actor: Actor) -> Self {
        Self { actor, ..self }
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}:{}:{}",
            self.ms,
            self.counter,
            self.actor.as_str()
        )
    }
}

// A stamp of the server's own actor, the only kind a scope's clock floor counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServerStamp(Stamp);

impl ServerStamp {
    pub fn new(stamp: Stamp) -> Option<Self> {
        if *stamp.actor() != Actor::SERVER {
            return None;
        }

        Some(Self(stamp))
    }

    pub fn stamp(&self) -> &Stamp {
        &self.0
    }
}

// Bytes past the length stay zero and an actor holds no zero byte, so the derived order is bytewise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Actor {
    bytes: [u8; Actor::MAX_BYTES],
    length: u8,
}

impl Actor {
    pub const MAX_BYTES: usize = 64;

    // `srv`, the actor of every stamp the server mints.
    pub const SERVER: Self = {
        let mut bytes = [0; Self::MAX_BYTES];
        bytes[0] = b's';
        bytes[1] = b'r';
        bytes[2] = b'v';
        Self { bytes, length: 3 }
    };

    const EMPTY: Self = Self {
        bytes: [0; Self::MAX_BYTES],
        length: 0,
    };

    pub fn new(text: &str) -> Result<Self, StampError> {
        let printable = text.bytes().all(|byte| matches!(byte, 0x20..=0x7e));
        if text.is_empty() || text.len() > Self::MAX_BYTES || !printable {
            return Err(StampError::Actor {
                max_bytes: Self::MAX_BYTES,
            });
        }

        let mut bytes = [0; Self::MAX_BYTES];
        bytes[..text.len()].copy_from_slice(text.as_bytes());

        Ok(Self {
            bytes,
            length: text.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        let bytes = &self.bytes[..usize::from(self.length)];
        match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => unreachable!("an actor holds printable ASCII only"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_actor_is_srv_as_any_parsed_actor() {
        let parsed = Actor::new("srv").unwrap();

        assert_eq!(Actor::SERVER, parsed);
    }

    #[test]
    fn a_stamp_orders_by_ms_then_counter_then_actor_bytes() {
        let mut stamps = [
            "5:1:srv", "5:1:Srv", "0:0:", "5:10:a", "5:9:a", "5:1:ab", "0:0:!",
        ]
        .map(|text| Stamp::parse(text).unwrap());

        stamps.sort();

        let texts = stamps.map(|stamp| stamp.to_string());
        assert_eq!(
            texts,
            [
                "0:0:", "0:0:!", "5:1:Srv", "5:1:ab", "5:1:srv", "5:9:a", "5:10:a"
            ]
        );
    }

    #[test]
    fn a_stamp_is_built_only_below_two_to_the_fifty_three_milliseconds() {
        let actor = Actor::new("r_aaaaaaaaaaaa").unwrap();

        let built = [9_007_199_254_740_991, 9_007_199_254_740_992]
            .map(|ms| Stamp::new(ms, 0, actor).map(|stamp| stamp.to_string()));

        assert_eq!(
            built,
            [
                Ok("9007199254740991:0:r_aaaaaaaaaaaa".to_string()),
                Err(StampError::MsBeyondSafe {
                    ms: "9007199254740992".into()
                }),
            ]
        );
    }

    #[test]
    fn each_refusal_names_the_part_that_failed() {
        let refused = [
            "1:0",
            "01:0:a",
            "18446744073709551616:0:a",
            "1:+1:a",
            "1:4294967296:a",
            "5:0:",
        ]
        .map(|text| Stamp::parse(text).err().map(|error| error.to_string()));

        assert_eq!(
            refused,
            [
                Some("a stamp lacks the two colons of ms:counter:actor".into()),
                Some("a stamp's ms is not plain decimal".into()),
                Some(r#"a stamp's ms of "18446744073709551616" is past 2^53 - 1"#.into()),
                Some("a stamp's counter is not plain decimal".into()),
                Some(r#"a stamp's counter of "4294967296" is past 2^32 - 1"#.into()),
                Some("a stamp's actor is not 1 to 64 printable ASCII bytes".into()),
            ]
        );
    }
}
