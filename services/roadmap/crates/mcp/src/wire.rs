use std::io;

use serde_json::Value;
use serde_json::ser::{Formatter, Serializer};

// An answer as the transcript writes it: compact, keys in byte order, past ASCII as lowercase `\u` escapes, `/` bare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireText(String);

impl WireText {
    pub fn new(value: &Value) -> WireText {
        let mut bytes = Vec::new();
        let mut serializer = Serializer::with_formatter(&mut bytes, AsciiFormatter);
        let written = serde::Serialize::serialize(value, &mut serializer);
        match written {
            Ok(()) => {}
            Err(error) => unreachable!("a JSON value always writes to memory: {error}"),
        }

        match String::from_utf8(bytes) {
            Ok(text) => WireText(text),
            Err(error) => unreachable!("an ASCII-escaped answer is UTF-8: {error}"),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

struct AsciiFormatter;

impl Formatter for AsciiFormatter {
    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        for piece in fragment.split_inclusive(|character: char| !character.is_ascii()) {
            let run = piece.trim_end_matches(|character: char| !character.is_ascii());
            writer.write_all(run.as_bytes())?;

            let mut units = [0u16; 2];
            for character in piece[run.len()..].chars() {
                for unit in character.encode_utf16(&mut units) {
                    write!(writer, "\\u{unit:04x}")?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_answer_is_compact_sorted_and_escapes_past_ascii_in_lowercase() {
        let answer = json!({
            "title": "Caf\u{e9}\u{e9} \u{1f600}!",
            "url": "https://app.example/#/app/t_0000000000000001",
            "count": 2,
            "nodes": [{"label": "Big task\n", "id": "a"}],
        });

        let written = WireText::new(&answer);

        assert_eq!(
            written.as_str(),
            r#"{"count":2,"nodes":[{"id":"a","label":"Big task\n"}],"title":"Caf\u00e9\u00e9 \ud83d\ude00!","url":"https://app.example/#/app/t_0000000000000001"}"#
        );
    }
}
