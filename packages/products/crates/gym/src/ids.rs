use std::ops::RangeInclusive;

use crate::errors::IdError;

// An id's text: the letters every gym id is written in, within its record's length.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct IdText(Box<str>);

impl IdText {
    const MINTED: RangeInclusive<usize> = 8..=64;

    // Whether an id is written in a byte. A gym reads an id for every set it ever logged, so each byte is looked up once.
    const ALPHABET: [bool; 256] = {
        let mut alphabet = [false; 256];
        let mut byte: u8 = 0;
        while byte < u8::MAX {
            alphabet[byte as usize] = byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
            byte += 1;
        }
        alphabet
    };

    pub(crate) fn new(
        record: &'static str,
        value: &str,
        length: RangeInclusive<usize>,
    ) -> Result<IdText, IdError> {
        let alphabet = &IdText::ALPHABET;
        let alphabet_fits = value.bytes().all(|byte| alphabet[usize::from(byte)]);
        if !length.contains(&value.len()) || !alphabet_fits {
            return Err(IdError::new(record, length));
        }

        Ok(IdText(value.into()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

// Whose gym it is, by the id the platform's credentials carry.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(Box<str>);

impl AccountId {
    pub fn new(value: &str) -> AccountId {
        AccountId(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkoutId(IdText);

impl WorkoutId {
    pub fn new(value: &str) -> Result<WorkoutId, IdError> {
        IdText::new("workout", value, IdText::MINTED).map(WorkoutId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SetId(IdText);

impl SetId {
    pub fn new(value: &str) -> Result<SetId, IdError> {
        IdText::new("set", value, IdText::MINTED).map(SetId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoutineId(IdText);

impl RoutineId {
    pub fn new(value: &str) -> Result<RoutineId, IdError> {
        IdText::new("routine", value, IdText::MINTED).map(RoutineId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

// A seed's name in letters or an own movement's minted id, so it may be shorter than a minted id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MovementId(IdText);

impl MovementId {
    pub const LENGTH: RangeInclusive<usize> = 1..=64;

    pub fn new(value: &str) -> Result<MovementId, IdError> {
        IdText::new("movement", value, MovementId::LENGTH).map(MovementId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoutineProposalId(IdText);

impl RoutineProposalId {
    pub fn new(value: &str) -> Result<RoutineProposalId, IdError> {
        IdText::new("routine proposal", value, IdText::MINTED).map(RoutineProposalId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkoutProposalId(IdText);

impl WorkoutProposalId {
    pub fn new(value: &str) -> Result<WorkoutProposalId, IdError> {
        IdText::new("workout proposal", value, IdText::MINTED).map(WorkoutProposalId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(IdText);

impl ThreadId {
    pub fn new(value: &str) -> Result<ThreadId, IdError> {
        IdText::new("conversation", value, IdText::MINTED).map(ThreadId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(IdText);

impl MessageId {
    pub fn new(value: &str) -> Result<MessageId, IdError> {
        IdText::new("message", value, IdText::MINTED).map(MessageId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId(IdText);

impl NoteId {
    pub fn new(value: &str) -> Result<NoteId, IdError> {
        IdText::new("note", value, IdText::MINTED).map(NoteId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

// The id whoever makes a link to the log gives it, so that asking again makes no second one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogShareId(IdText);

impl LogShareId {
    pub fn new(value: &str) -> Result<LogShareId, IdError> {
        IdText::new("log link", value, IdText::MINTED).map(LogShareId)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minted_id_is_8_to_64_letters_and_a_movement_s_may_be_shorter() {
        assert_eq!(SetId::new("set00001").unwrap().as_str(), "set00001");
        assert_eq!(MovementId::new("dip").unwrap().as_str(), "dip");

        assert_eq!(
            SetId::new("set_1").unwrap_err().to_string(),
            "a set id is 8 to 64 of A-Z, a-z, 0-9, _ and -, and this one is not"
        );
        assert_eq!(
            MovementId::new("bench press").unwrap_err().to_string(),
            "a movement id is 1 to 64 of A-Z, a-z, 0-9, _ and -, and this one is not"
        );
    }

    #[test]
    fn an_id_is_written_in_letters_digits_and_two_marks_alone() {
        let characters = char::MIN..=char::MAX;
        let taken = characters.filter(|character| MovementId::new(&character.to_string()).is_ok());
        assert_eq!(
            taken.collect::<String>(),
            "-0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz"
        );

        let one_other = [
            "\u{e9}set0001",
            "set\u{e9}0001",
            "set0001\u{e9}",
            "set0001 ",
        ];
        assert_eq!(one_other.map(|text| SetId::new(text).is_ok()), [false; 4]);
    }

    #[test]
    fn an_id_ends_at_its_records_length_and_not_past_it() {
        let lengths = [0, 1, 7, 8, 64, 65].map(|length| "a".repeat(length));

        let minted = lengths.each_ref().map(|text| WorkoutId::new(text).is_ok());
        let movement = lengths.each_ref().map(|text| MovementId::new(text).is_ok());

        assert_eq!(minted, [false, false, false, true, true, false]);
        assert_eq!(movement, [false, true, true, true, true, false]);
    }
}
