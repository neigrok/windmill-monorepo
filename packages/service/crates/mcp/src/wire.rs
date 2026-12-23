use std::fmt;
use std::io;
use std::str;

use serde::{Serialize, Serializer};
use serde_json::ser::{Formatter, Serializer as JsonSerializer};

// JSON as the transcript writes it: compact, keys in byte order, past ASCII as lowercase `\u` escapes, `/` bare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WireText(String);

impl WireText {
    // Its length is counted before it is written, so its memory is its length and no more.
    pub fn new<T: Serialize>(value: &T) -> WireText {
        let mut text = WireText(String::with_capacity(WireText::length(value)));
        text.push(value);
        text
    }

    // How long the value's text is, counted and written nowhere.
    pub fn length<T: Serialize>(value: &T) -> usize {
        match WireText::length_within(value, usize::MAX) {
            Some(length) => length,
            None => unreachable!("no text in memory is longer than the longest"),
        }
    }

    // As `length`, none where the text is past `most`, and counted no further.
    pub fn length_within<T: Serialize>(value: &T, most: usize) -> Option<usize> {
        let mut length = Length { bytes: 0, most };

        match fmt::write(&mut length, format_args!("{}", WireJson(value))) {
            Ok(()) => Some(length.bytes),
            Err(fmt::Error) => None,
        }
    }

    // The value's text after what is written already.
    pub fn push<T: Serialize>(&mut self, value: &T) {
        match fmt::write(&mut self.0, format_args!("{}", WireJson(value))) {
            Ok(()) => {}
            Err(error) => unreachable!("a JSON value always writes to memory: {error}"),
        }
    }

    // A mark between two texts, or one that opens or closes a list of them.
    pub fn push_mark(&mut self, mark: char) {
        self.0.push(mark);
    }

    // Room for a text `length` bytes long in all, taken at once.
    pub fn reserve(&mut self, length: usize) {
        self.0.reserve_exact(length.saturating_sub(self.0.len()));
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

// A value as the string its wire text is, written into the text that holds it with no copy of it in between.
pub struct Quoted<'a, T>(&'a T);

impl<'a, T> Quoted<'a, T> {
    pub fn new(value: &'a T) -> Quoted<'a, T> {
        Quoted(value)
    }
}

impl<T: Serialize> Serialize for Quoted<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&WireJson(self.0))
    }
}

// A value displayed as its wire text.
struct WireJson<'a, T>(&'a T);

impl<T: Serialize> fmt::Display for WireJson<'_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut serializer = JsonSerializer::with_formatter(TextWriter(formatter), AsciiFormatter);

        self.0.serialize(&mut serializer).map_err(|_| fmt::Error)
    }
}

// Counts what is written to it, and refuses what would pass `most`.
struct Length {
    bytes: usize,
    most: usize,
}

impl fmt::Write for Length {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes = self.bytes.saturating_add(text.len());

        match self.bytes > self.most {
            true => Err(fmt::Error),
            false => Ok(()),
        }
    }
}

// The bytes a serializer writes, handed on as the text they are: it writes no piece of a character.
struct TextWriter<'a, 'b>(&'a mut fmt::Formatter<'b>);

impl io::Write for TextWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = str::from_utf8(bytes).map_err(io::Error::other)?;

        self.0.write_str(text).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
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
    use serde_json::{Value, json};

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

    #[test]
    fn a_text_is_counted_unwritten_as_far_as_its_cap_and_held_as_a_string_in_another() {
        let answer = json!({"title": "Caf\u{e9} \"Big\" \u{1f600}\n", "done": [true, null, 1.5]});
        let written = WireText::new(&answer).into_string();

        let counted = [0, written.len() - 1, written.len(), usize::MAX]
            .map(|most| WireText::length_within(&answer, most));
        let held = WireText::new(&Quoted::new(&answer));

        assert_eq!(
            counted,
            [None, None, Some(written.len()), Some(written.len())]
        );
        assert_eq!(held, WireText::new(&Value::String(written)));
    }
}
