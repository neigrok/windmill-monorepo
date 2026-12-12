use std::cmp::Ordering;

use crate::errors::CanonicalError;
use crate::json::Json;

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canonical(String);

impl Canonical {
    pub fn new(value: &Json) -> Self {
        let mut text = String::new();
        Self::write(value, &mut text);

        Self(text)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, CanonicalError> {
        let value = Json::parse(bytes).map_err(CanonicalError::NotJson)?;
        let canonical = Self::new(&value);
        let encoded = canonical.as_str().as_bytes();
        if encoded == bytes {
            return Ok(canonical);
        }

        let at = encoded.iter().zip(bytes).take_while(|(ours, theirs)| ours == theirs).count();
        Err(CanonicalError::NotCanonical { at })
    }

    pub fn compare_record_ids(a: &Self, b: &Self) -> Ordering {
        a.as_str().as_bytes().cmp(b.as_str().as_bytes())
    }

    pub fn write(value: &Json, out: &mut String) {
        match value {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Number(number) => number.write(out),
            Json::String(text) => Self::write_str(text, out),
            Json::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    Self::write(item, out);
                }
                out.push(']');
            }
            Json::Object(object) => {
                out.push('{');
                for (index, (key, item)) in object.members().iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    Self::write_str(key, out);
                    out.push(':');
                    Self::write(item, out);
                }
                out.push('}');
            }
        }
    }

    pub fn write_str(text: &str, out: &mut String) {
        out.push('"');

        for character in text.chars() {
            match character {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\u{c}' => out.push_str("\\f"),
                '\r' => out.push_str("\\r"),
                '\0'..='\u{1f}' => {
                    let code = character as u8;
                    let high = HEX_DIGITS[usize::from(code >> 4)];
                    let low = HEX_DIGITS[usize::from(code & 0x0f)];
                    out.push_str("\\u00");
                    out.push(char::from(high));
                    out.push(char::from(low));
                }
                _ => out.push(character),
            }
        }

        out.push('"');
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::{btree_map, vec};
    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use super::*;
    use crate::errors::JsonError;
    use crate::json::Object;
    use crate::number::Number;

    #[test]
    fn every_encoding_parses_back_to_its_value_and_is_canonical() {
        let text = vec(any::<char>(), 0..6).prop_map(String::from_iter);
        let leaf = prop_oneof![
            Just(Json::Null),
            any::<bool>().prop_map(Json::Bool),
            any::<u64>().prop_filter_map("a finite double", |bits| {
                Number::new(f64::from_bits(bits)).ok().map(Json::Number)
            }),
            text.clone().prop_map(|text| Json::String(text.into())),
        ];
        let values = leaf.prop_recursive(4, 48, 6, move |inner| {
            prop_oneof![
                vec(inner.clone(), 0..6).prop_map(|items| Json::Array(items.into())),
                btree_map(text.clone().prop_map(String::into_boxed_str), inner, 0..6)
                    .prop_map(|members| Json::Object(Object::new(members))),
            ]
        });

        let outcome = TestRunner::deterministic().run(&values, |value| {
            let canonical = Canonical::new(&value);
            let reparsed = Json::parse(canonical.as_str().as_bytes());
            let rechecked = Canonical::parse(canonical.as_str().as_bytes());

            prop_assert_eq!(reparsed, Ok(value));
            prop_assert_eq!(rechecked, Ok(canonical));
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn strings_escape_quote_backslash_and_controls_only() {
        let controls: String = (0..0x20).filter_map(char::from_u32).collect();
        let text = format!("{controls}\"\\/\u{7f}\u{2028}\u{e9}\u{1f600}");

        let canonical = Canonical::new(&Json::String(text.into()));

        assert_eq!(
            canonical.as_str(),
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
        ids.sort_by(Canonical::compare_record_ids);

        assert_eq!(ids, [private_use, emoji, tuple]);
    }

    #[test]
    fn writing_appends_to_the_callers_buffer() {
        let value = Json::parse(br#"{"b":[1.50,true],"a":null}"#).unwrap();
        let mut page = String::from("[");

        Canonical::write(&value, &mut page);
        Canonical::write(&value, &mut page);

        assert_eq!(
            page,
            r#"[{"a":null,"b":[1.5,true]}{"a":null,"b":[1.5,true]}"#
        );
    }

    #[test]
    fn parsing_accepts_only_bytes_that_reencode_to_themselves() {
        let parsed = [
            r#"{"a":1,"b":[]}"#,
            r#"{"b":1,"a":2}"#,
            r#"[1.0]"#,
            r#""\u0041""#,
            r#"{"a":1,"a":1}"#,
        ]
        .map(|text| Canonical::parse(text.as_bytes()));

        assert_eq!(
            parsed,
            [
                Ok(Canonical(r#"{"a":1,"b":[]}"#.into())),
                Err(CanonicalError::NotCanonical { at: 2 }),
                Err(CanonicalError::NotCanonical { at: 2 }),
                Err(CanonicalError::NotCanonical { at: 1 }),
                Err(CanonicalError::NotJson(JsonError::RepeatedKey {
                    at: 7,
                    key: "a".into()
                })),
            ]
        );
    }
}
