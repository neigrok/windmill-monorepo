use crate::json::Json;
use crate::number::Number;

// A scope's sequence number, a row's seq and a text's rev: a safe integer from zero on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(u64);

impl Seq {
    pub const ZERO: Self = Self(0);
    pub const FIRST: Self = Self(1);

    pub fn new(value: u64) -> Option<Self> {
        if value > Number::MAX_SAFE_COUNT {
            return None;
        }

        Some(Self(value))
    }

    pub fn parse(value: &Json) -> Option<Self> {
        value.as_number().and_then(Number::safe_count).map(Self)
    }

    // A seq, or none where the wire says null: no row or no scope stood there.
    pub fn parse_nullable(value: &Json) -> Option<Option<Self>> {
        match value {
            Json::Null => Some(None),
            Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_) => Self::parse(value).map(Some),
        }
    }

    pub fn get(self) -> u64 {
        self.0
    }

    pub fn to_json(self) -> Json {
        Json::Number(Number::count(self.0))
    }

    // The seq after this one; a scope's seq never reaches the safe bound.
    pub fn next(self) -> Self {
        let Some(next) = Self::new(self.0 + 1) else {
            unreachable!("a seq stays below the safe bound");
        };
        next
    }
}

// A serial field's value, which the server numbers within a scope: a safe integer from one on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Serial(u64);

impl Serial {
    pub fn new(value: u64) -> Option<Self> {
        if value == 0 || value > Number::MAX_SAFE_COUNT {
            return None;
        }

        Some(Self(value))
    }

    pub fn parse(value: &Json) -> Option<Self> {
        value.as_number().and_then(Number::safe_count).and_then(Self::new)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

// A replica's count of its intents: an intent's n from one on, and the last n admitted from zero on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IntentNumber(u64);

impl IntentNumber {
    pub const ZERO: Self = Self(0);
    pub const FIRST: Self = Self(1);
    pub const LAST: Self = Self(Number::MAX_SAFE_COUNT);

    pub fn new(value: u64) -> Option<Self> {
        if value > Number::MAX_SAFE_COUNT {
            return None;
        }

        Some(Self(value))
    }

    pub fn parse(value: &Json) -> Option<Self> {
        value.as_number().and_then(Number::safe_count).map(Self)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

// The order the platform named an account in: every name it sends later carries a greater one; zero before any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NameOrder(u64);

impl NameOrder {
    pub const ZERO: Self = Self(0);

    pub fn new(value: u64) -> Option<Self> {
        if value > Number::MAX_SAFE_COUNT {
            return None;
        }

        Some(Self(value))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

// The order a link asked an account's fence in: every link after it carries a greater one, and its release the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FenceOrder(u64);

impl FenceOrder {
    pub fn new(value: u64) -> Option<Self> {
        if value == 0 || value > Number::MAX_SAFE_COUNT {
            return None;
        }

        Some(Self(value))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seq_runs_from_zero_and_a_serial_from_one_both_to_two_to_the_53_minus_one() {
        let seqs = [0, Number::MAX_SAFE_COUNT, Number::MAX_SAFE_COUNT + 1].map(Seq::new);
        let serials = [0, 1, Number::MAX_SAFE_COUNT, Number::MAX_SAFE_COUNT + 1].map(Serial::new);

        let seqs = seqs.map(|seq| seq.map(Seq::get));
        let serials = serials.map(|serial| serial.map(Serial::get));

        assert_eq!(seqs, [Some(0), Some(Number::MAX_SAFE_COUNT), None]);
        assert_eq!(serials, [None, Some(1), Some(Number::MAX_SAFE_COUNT), None]);
    }
}
