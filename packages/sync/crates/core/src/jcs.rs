use std::error::Error;
use std::fmt;

use crate::json::{Json, JsonError};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Canonical(Vec<u8>);

impl Canonical {
    pub fn new(value: &Json) -> Self {
        let mut bytes = Vec::new();
        Self::write(value, &mut bytes);
        Self(bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, CanonicalError> {
        let value = Json::parse(bytes).map_err(CanonicalError::NotJson)?;
        let canonical = Self::new(&value);
        if canonical.0 == bytes {
            return Ok(canonical);
        }

        let at = canonical.0.iter().zip(bytes).take_while(|(ours, theirs)| ours == theirs).count();
        Err(CanonicalError::NotCanonical { at })
    }

    pub fn write(value: &Json, out: &mut Vec<u8>) {
        match value {
            Json::Null => out.extend_from_slice(b"null"),
            Json::Bool(true) => out.extend_from_slice(b"true"),
            Json::Bool(false) => out.extend_from_slice(b"false"),
            Json::Number(number) => number.write(out),
            Json::String(text) => Self::write_str(text, out),
            Json::Array(items) => {
                out.push(b'[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    Self::write(item, out);
                }
                out.push(b']');
            }
            Json::Object(object) => {
                out.push(b'{');
                for (index, (key, item)) in object.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    Self::write_str(key, out);
                    out.push(b':');
                    Self::write(item, out);
                }
                out.push(b'}');
            }
        }
    }

    pub fn write_str(text: &str, out: &mut Vec<u8>) {
        let bytes = text.as_bytes();
        out.push(b'"');

        let mut run = 0;
        for (at, &byte) in bytes.iter().enumerate() {
            let unicode;
            let escaped: &[u8] = match byte {
                b'"' => b"\\\"",
                b'\\' => b"\\\\",
                0x08 => b"\\b",
                b'\t' => b"\\t",
                b'\n' => b"\\n",
                0x0c => b"\\f",
                b'\r' => b"\\r",
                0x00..=0x1f => {
                    let high = HEX_DIGITS[usize::from(byte >> 4)];
                    let low = HEX_DIGITS[usize::from(byte & 0x0f)];
                    unicode = [b'\\', b'u', b'0', b'0', high, low];
                    &unicode
                }
                _ => continue,
            };
            out.extend_from_slice(&bytes[run..at]);
            out.extend_from_slice(escaped);
            run = at + 1;
        }

        out.extend_from_slice(&bytes[run..]);
        out.push(b'"');
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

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

impl Error for CanonicalError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::NotJson(error) => Some(error),
            Self::NotCanonical { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::{btree_map, vec};
    use proptest::prelude::*;

    use super::*;
    use crate::json::Object;
    use crate::number::Number;

    fn any_json() -> impl Strategy<Value = Json> {
        let text = vec(any::<char>(), 0..6).prop_map(String::from_iter);
        let leaf = prop_oneof![
            Just(Json::Null),
            any::<bool>().prop_map(Json::Bool),
            any::<u64>().prop_filter_map("a finite double", |bits| {
                Number::new(f64::from_bits(bits)).ok().map(Json::Number)
            }),
            text.clone().prop_map(|text| Json::String(text.into())),
        ];

        leaf.prop_recursive(4, 48, 6, move |inner| {
            prop_oneof![
                vec(inner.clone(), 0..6).prop_map(|items| Json::Array(items.into())),
                btree_map(text.clone().prop_map(String::into_boxed_str), inner, 0..6)
                    .prop_map(|members| Json::Object(Object::new(members))),
            ]
        })
    }

    proptest! {
        #[test]
        fn every_encoding_parses_back_to_its_value_and_is_canonical(value in any_json()) {
            let canonical = Canonical::new(&value);

            prop_assert_eq!(Json::parse(canonical.as_bytes()), Ok(value));
            prop_assert_eq!(Canonical::parse(canonical.as_bytes()), Ok(canonical));
        }
    }

    #[test]
    fn strings_escape_quote_backslash_and_controls_only() {
        let controls: String = (0..0x20).filter_map(char::from_u32).collect();
        let text = format!("{controls}\"\\/\u{7f}\u{2028}\u{e9}\u{1f600}");

        let canonical = Canonical::new(&Json::String(text.into()));
        let encoded = String::from_utf8(canonical.into_bytes()).unwrap();

        assert_eq!(
            encoded,
            concat!(
                r#""\u0000\u0001\u0002\u0003\u0004\u0005\u0006\u0007\b\t\n\u000b\f\r\u000e\u000f"#,
                r#"\u0010\u0011\u0012\u0013\u0014\u0015\u0016\u0017\u0018\u0019\u001a\u001b\u001c\u001d"#,
                r#"\u001e\u001f\"\\/"#,
                "\u{7f}\u{2028}\u{e9}\u{1f600}\"",
            )
        );
    }

    #[test]
    fn records_order_by_the_utf8_bytes_of_their_canonical_ids() {
        let private_use = Canonical::new(&Json::String("\u{e000}".into()));
        let emoji = Canonical::new(&Json::String("\u{1f600}".into()));
        let tuple = Canonical::new(&Json::Array(
            ["a".into(), "b".into()].map(Json::String).into(),
        ));

        let mut ids = [emoji.clone(), tuple.clone(), private_use.clone()];
        ids.sort();

        assert_eq!(ids, [private_use, emoji, tuple]);
    }

    #[test]
    fn writing_appends_to_the_callers_buffer() {
        let value = Json::parse(br#"{"b":[1.50,true],"a":null}"#).unwrap();
        let mut page = b"[".to_vec();

        Canonical::write(&value, &mut page);
        Canonical::write(&value, &mut page);

        assert_eq!(
            page,
            br#"[{"a":null,"b":[1.5,true]}{"a":null,"b":[1.5,true]}"#
        );
    }

    #[test]
    fn parsing_accepts_only_bytes_that_reencode_to_themselves() {
        let parsed = [
            r#"{"a":1,"b":[]}"#,
            r#"{"b":1,"a":2}"#,
            r#"[1.0]"#,
            r#" [1]"#,
            r#""\u0041""#,
            r#""\/""#,
            r#"{"a":1,"a":1}"#,
        ]
        .map(|text| Canonical::parse(text.as_bytes()).map(Canonical::into_bytes));

        assert_eq!(
            parsed,
            [
                Ok(br#"{"a":1,"b":[]}"#.to_vec()),
                Err(CanonicalError::NotCanonical { at: 2 }),
                Err(CanonicalError::NotCanonical { at: 2 }),
                Err(CanonicalError::NotCanonical { at: 0 }),
                Err(CanonicalError::NotCanonical { at: 1 }),
                Err(CanonicalError::NotCanonical { at: 1 }),
                Err(CanonicalError::NotJson(JsonError::RepeatedKey {
                    at: 7,
                    key: "a".into()
                })),
            ]
        );
    }
}
