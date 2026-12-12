use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use crate::limits::JSON_MAX_DEPTH;
use crate::number::{LiteralError, Number};

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(Number),
    String(Box<str>),
    Array(Box<[Json]>),
    Object(Object),
}

impl Json {
    pub fn parse(text: &[u8]) -> Result<Self, JsonError> {
        let text = std::str::from_utf8(text).map_err(|error| JsonError::NotUtf8 {
            at: error.valid_up_to(),
        })?;

        let mut reader = Reader { text, at: 0 };
        let value = reader.value()?;

        reader.skip_whitespace();
        if reader.at < text.len() {
            return Err(JsonError::TrailingText { at: reader.at });
        }

        Ok(value)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    pub fn as_number(&self) -> Option<Number> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Object(_) => {
                None
            }
        }
    }

    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(object) => Some(object),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Array(_) => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object()?.get(key)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object(Box<[(Box<str>, Json)]>);

impl Object {
    pub fn new(members: BTreeMap<Box<str>, Json>) -> Self {
        let mut members: Vec<(Box<str>, Json)> = members.into_iter().collect();
        members.sort_by(|(a, _), (b, _)| utf16_order(a, b));

        Self(members.into_boxed_slice())
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        let found = self.0.binary_search_by(|(probe, _)| utf16_order(probe, key)).ok()?;
        self.0.get(found).map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Json)> {
        self.0.iter().map(|(key, value)| (&**key, value))
    }
}

pub fn utf16_order(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

enum Open {
    Array(Vec<Json>),
    Object {
        members: BTreeMap<Box<str>, Json>,
        key: Box<str>,
    },
}

impl Reader<'_> {
    fn value(&mut self) -> Result<Json, JsonError> {
        let mut open = Vec::new();

        loop {
            // A scalar or an empty container is a whole value; any other container opens.
            self.skip_whitespace();
            let mut value = match self.peek() {
                Some(b'{' | b'[') if open.len() == JSON_MAX_DEPTH => {
                    return Err(JsonError::TooDeep { at: self.at });
                }
                Some(b'{') => {
                    self.at += 1;
                    self.skip_whitespace();
                    if self.peek() != Some(b'}') {
                        let members = BTreeMap::new();
                        let key = self.key(&members)?;
                        open.push(Open::Object { members, key });
                        continue;
                    }

                    self.at += 1;
                    Json::Object(Object::default())
                }
                Some(b'[') => {
                    self.at += 1;
                    self.skip_whitespace();
                    if self.peek() != Some(b']') {
                        open.push(Open::Array(Vec::new()));
                        continue;
                    }

                    self.at += 1;
                    Json::Array(Box::default())
                }
                Some(b'"') => Json::String(self.string()?),
                Some(b't') => self.word("true", Json::Bool(true))?,
                Some(b'f') => self.word("false", Json::Bool(false))?,
                Some(b'n') => self.word("null", Json::Null)?,
                Some(b'-' | b'0'..=b'9') => self.number()?,
                Some(_) | None => return Err(self.expected("a value")),
            };

            // The whole value closes every container it ends, up to one that a ',' continues.
            loop {
                let Some(innermost) = open.pop() else {
                    return Ok(value);
                };

                self.skip_whitespace();
                match innermost {
                    Open::Array(mut items) => {
                        items.push(value);
                        if self.peek() == Some(b',') {
                            self.at += 1;
                            open.push(Open::Array(items));
                            break;
                        }

                        self.take(b']', "',' or ']'")?;
                        value = Json::Array(items.into_boxed_slice());
                    }
                    Open::Object { mut members, key } => {
                        members.insert(key, value);
                        if self.peek() == Some(b',') {
                            self.at += 1;
                            let key = self.key(&members)?;
                            open.push(Open::Object { members, key });
                            break;
                        }

                        self.take(b'}', "',' or '}'")?;
                        value = Json::Object(Object::new(members));
                    }
                }
            }
        }
    }

    fn key(&mut self, members: &BTreeMap<Box<str>, Json>) -> Result<Box<str>, JsonError> {
        self.skip_whitespace();
        if self.peek() != Some(b'"') {
            return Err(self.expected("a key"));
        }

        let at = self.at;
        let key = self.string()?;
        if members.contains_key(&key) {
            return Err(JsonError::RepeatedKey { at, key });
        }

        self.skip_whitespace();
        self.take(b':', "':'")?;

        Ok(key)
    }

    fn string(&mut self) -> Result<Box<str>, JsonError> {
        let opened = self.at;
        self.at += 1;
        let mut decoded = String::new();

        loop {
            let start = self.at;
            let rest = self.text.as_bytes().get(start..).unwrap_or_default();
            let plain = rest
                .iter()
                .take_while(|&&byte| byte != b'"' && byte != b'\\' && byte >= 0x20)
                .count();
            self.at += plain;
            let run = &self.text[start..self.at];

            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    if decoded.is_empty() {
                        return Ok(Box::from(run));
                    }
                    decoded.push_str(run);
                    return Ok(decoded.into_boxed_str());
                }
                Some(b'\\') => {
                    decoded.push_str(run);
                    decoded.push(self.escape(opened)?);
                }
                Some(_) => return Err(JsonError::UnescapedControl { at: self.at }),
                None => return Err(JsonError::UnterminatedString { at: opened }),
            }
        }
    }

    fn escape(&mut self, opened: usize) -> Result<char, JsonError> {
        let at = self.at;
        self.at += 1;
        let Some(escaped) = self.peek() else {
            return Err(JsonError::UnterminatedString { at: opened });
        };
        self.at += 1;

        match escaped {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\u{8}'),
            b'f' => Ok('\u{c}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => self.unicode_escape(at),
            _ => Err(JsonError::UnknownEscape { at }),
        }
    }

    fn unicode_escape(&mut self, at: usize) -> Result<char, JsonError> {
        let unit = self.hex_unit(at)?;
        if !(0xD800..=0xDBFF).contains(&unit) {
            return char::from_u32(unit).ok_or(JsonError::LoneSurrogate { at });
        }

        let second = self.at;
        let rest = self.text.as_bytes().get(second..).unwrap_or_default();
        if !rest.starts_with(b"\\u") {
            return Err(JsonError::LoneSurrogate { at });
        }
        self.at += 2;

        let low = self.hex_unit(second)?;
        if !(0xDC00..=0xDFFF).contains(&low) {
            return Err(JsonError::LoneSurrogate { at });
        }

        let code_point = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
        char::from_u32(code_point).ok_or(JsonError::LoneSurrogate { at })
    }

    fn hex_unit(&mut self, at: usize) -> Result<u32, JsonError> {
        let digits = self
            .text
            .get(self.at..self.at + 4)
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or(JsonError::ShortUnicodeEscape { at })?;
        self.at += 4;

        u32::from_str_radix(digits, 16).map_err(|_| JsonError::ShortUnicodeEscape { at })
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        let start = self.at;
        let rest = self.text.as_bytes().get(start..).unwrap_or_default();
        let length = rest
            .iter()
            .take_while(|byte| matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
            .count();
        self.at += length;

        let literal = &self.text[start..self.at];
        let number =
            Number::parse(literal).map_err(|error| JsonError::Number { at: start, error })?;
        Ok(Json::Number(number))
    }

    fn word(&mut self, word: &'static str, value: Json) -> Result<Json, JsonError> {
        let rest = self.text.as_bytes().get(self.at..).unwrap_or_default();
        if !rest.starts_with(word.as_bytes()) {
            return Err(self.expected(word));
        }
        self.at += word.len();

        Ok(value)
    }

    fn take(&mut self, byte: u8, expected: &'static str) -> Result<(), JsonError> {
        if self.peek() != Some(byte) {
            return Err(self.expected(expected));
        }
        self.at += 1;

        Ok(())
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn expected(&self, what: &'static str) -> JsonError {
        JsonError::Expected { at: self.at, what }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum JsonError {
    NotUtf8 { at: usize },
    Expected { at: usize, what: &'static str },
    TrailingText { at: usize },
    UnterminatedString { at: usize },
    UnescapedControl { at: usize },
    UnknownEscape { at: usize },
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
            Self::UnknownEscape { at } => write!(formatter, "an unknown escape at byte {at}"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_order_by_utf16_code_units_not_by_utf8_bytes() {
        let private_use = "\u{e000}";
        let emoji = "\u{1f600}";

        assert_eq!(utf16_order(emoji, private_use), Ordering::Less);
        assert_eq!(
            emoji.as_bytes().cmp(private_use.as_bytes()),
            Ordering::Greater
        );
    }

    #[test]
    fn an_object_keeps_its_keys_in_utf16_order_and_finds_each() {
        let parsed = Json::parse(br#"{"\ue000":1,"b":2,"\ud83d\ude00":3,"a":4}"#).unwrap();
        let object = parsed.as_object().unwrap();

        let keys: Vec<&str> = object.iter().map(|(key, _)| key).collect();
        let found = ["a", "\u{e000}", "\u{1f600}", "c"]
            .map(|key| object.get(key).and_then(Json::as_number).map(Number::get));

        assert_eq!(keys, ["a", "b", "\u{1f600}", "\u{e000}"]);
        assert_eq!(found, [Some(4.0), Some(1.0), Some(3.0), None]);
    }

    #[test]
    fn a_repeated_key_is_refused_at_any_depth_and_in_any_spelling() {
        let refused = [
            r#"{"a":1,"a":2}"#,
            r#"{"b":1,"a":2,"b":3}"#,
            r#"[{"\u0061":1,"a":2}]"#,
        ]
        .map(|text| Json::parse(text.as_bytes()));

        assert_eq!(
            refused,
            [
                Err(JsonError::RepeatedKey {
                    at: 7,
                    key: "a".into()
                }),
                Err(JsonError::RepeatedKey {
                    at: 13,
                    key: "b".into()
                }),
                Err(JsonError::RepeatedKey {
                    at: 13,
                    key: "a".into()
                }),
            ]
        );
    }

    #[test]
    fn the_grammar_refuses_what_strict_json_does_not_allow() {
        let refused = [
            "",
            "[1,]",
            r#"{"a":1,}"#,
            "{'a':1}",
            "[1 2]",
            r#"{"a" 1}"#,
            "tru",
            "NaN",
            "-Infinity",
            "01",
            "1 2",
            "\"a\tb\"",
            r#""\x""#,
            r#""\u12""#,
            r#""\udc00""#,
            r#""\ud800\u0041""#,
            r#""\ud800\u12""#,
            r#""abc"#,
            r#""ab\"#,
            "1e400",
            "[1e-400]",
        ]
        .map(|text| Json::parse(text.as_bytes()));

        assert_eq!(
            refused,
            [
                Err(JsonError::Expected {
                    at: 0,
                    what: "a value"
                }),
                Err(JsonError::Expected {
                    at: 3,
                    what: "a value"
                }),
                Err(JsonError::Expected {
                    at: 7,
                    what: "a key"
                }),
                Err(JsonError::Expected {
                    at: 1,
                    what: "a key"
                }),
                Err(JsonError::Expected {
                    at: 3,
                    what: "',' or ']'"
                }),
                Err(JsonError::Expected { at: 5, what: "':'" }),
                Err(JsonError::Expected {
                    at: 0,
                    what: "true"
                }),
                Err(JsonError::Expected {
                    at: 0,
                    what: "a value"
                }),
                Err(JsonError::Number {
                    at: 0,
                    error: LiteralError::Malformed
                }),
                Err(JsonError::Number {
                    at: 0,
                    error: LiteralError::Malformed
                }),
                Err(JsonError::TrailingText { at: 2 }),
                Err(JsonError::UnescapedControl { at: 2 }),
                Err(JsonError::UnknownEscape { at: 1 }),
                Err(JsonError::ShortUnicodeEscape { at: 1 }),
                Err(JsonError::LoneSurrogate { at: 1 }),
                Err(JsonError::LoneSurrogate { at: 1 }),
                Err(JsonError::ShortUnicodeEscape { at: 7 }),
                Err(JsonError::UnterminatedString { at: 0 }),
                Err(JsonError::UnterminatedString { at: 0 }),
                Err(JsonError::Number {
                    at: 0,
                    error: LiteralError::RoundsToInfinity
                }),
                Err(JsonError::Number {
                    at: 1,
                    error: LiteralError::RoundsToZero
                }),
            ]
        );
        assert_eq!(
            Json::parse(b"[\"\xff\"]"),
            Err(JsonError::NotUtf8 { at: 2 })
        );
    }

    #[test]
    fn objects_nest_a_thousand_deep_and_no_deeper() {
        let deepest = format!("{}{{}}{}", r#"{"a":"#.repeat(999), "}".repeat(999));
        let deeper = format!("{}{{}}{}", r#"{"a":"#.repeat(1_000), "}".repeat(1_000));

        let mut nested = Json::Object(Object::default());
        for _ in 0..999 {
            let members = BTreeMap::from([("a".into(), nested)]);
            nested = Json::Object(Object::new(members));
        }

        assert_eq!(Json::parse(deepest.as_bytes()), Ok(nested));
        assert_eq!(
            Json::parse(deeper.as_bytes()),
            Err(JsonError::TooDeep { at: 5_000 })
        );
    }
}
