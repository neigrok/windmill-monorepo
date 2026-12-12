use std::error::Error;
use std::fmt;

use crate::limits::JSON_MAX_DEPTH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberError {
    NotANumber,
    Infinite,
}

impl fmt::Display for NumberError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber => formatter.write_str("NaN is not a JSON number"),
            Self::Infinite => formatter.write_str("an infinity is not a JSON number"),
        }
    }
}

impl Error for NumberError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiteralError {
    Malformed,
    RoundsToInfinity,
    RoundsToZero,
}

impl fmt::Display for LiteralError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => formatter.write_str("not a JSON number literal"),
            Self::RoundsToInfinity => formatter.write_str("a number literal rounds to infinity"),
            Self::RoundsToZero => formatter.write_str("a nonzero number literal rounds to zero"),
        }
    }
}

impl Error for LiteralError {}

#[derive(Clone, Debug, PartialEq)]
pub enum JsonError {
    NotUtf8 { at: usize },
    Expected { at: usize, what: &'static str },
    TrailingText { at: usize },
    UnterminatedString { at: usize },
    UnescapedControl { at: usize },
    UnknownEscape { at: usize, escape: u8 },
    ShortUnicodeEscape { at: usize },
    LoneSurrogate { at: usize },
    Number { at: usize, error: LiteralError },
    TooDeep { at: usize },
    RepeatedKey { at: usize, key: Box<str> },
}

impl fmt::Display for JsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 { at } => write!(formatter, "the text is not UTF-8 from byte {at}"),
            Self::Expected { at, what } => write!(formatter, "expected {what} at byte {at}"),
            Self::TrailingText { at } => write!(formatter, "text follows the value at byte {at}"),
            Self::UnterminatedString { at } => {
                write!(formatter, "the string opened at byte {at} never closes")
            }
            Self::UnescapedControl { at } => {
                write!(formatter, "a control character is not escaped at byte {at}")
            }
            Self::UnknownEscape { at, escape } => {
                let escape = escape.escape_ascii();
                write!(formatter, "the escape \\{escape} at byte {at} is unknown")
            }
            Self::ShortUnicodeEscape { at } => {
                write!(
                    formatter,
                    "a \\u escape lacks its four hex digits at byte {at}"
                )
            }
            Self::LoneSurrogate { at } => write!(formatter, "a lone surrogate at byte {at}"),
            Self::Number { at, error } => write!(formatter, "{error} at byte {at}"),
            Self::TooDeep { at } => {
                write!(
                    formatter,
                    "a container at byte {at} nests deeper than {JSON_MAX_DEPTH}"
                )
            }
            Self::RepeatedKey { at, key } => {
                write!(
                    formatter,
                    "the key {key:?} at byte {at} repeats in its object"
                )
            }
        }
    }
}

impl Error for JsonError {}

#[derive(Clone, Debug, PartialEq)]
pub enum CanonicalError {
    NotJson(JsonError),
    NotCanonical { at: usize },
}

impl fmt::Display for CanonicalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "not JSON: {error}"),
            Self::NotCanonical { at } => {
                write!(
                    formatter,
                    "not canonical: the value re-encodes differently from byte {at}"
                )
            }
        }
    }
}

impl Error for CanonicalError {}
