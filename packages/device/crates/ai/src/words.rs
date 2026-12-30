use std::fmt;

use sync_core::json::Json;

// A text that a person or a model wrote. Whoever holds it reads it, and what prints a value for us learns its length alone.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Words(String);

impl Words {
    pub fn new(text: String) -> Words {
        Words(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn push(&mut self, more: &Words) {
        self.0.push_str(&more.0);
    }

    // The first so many bytes of it, or none where they end inside a character or past its end.
    pub fn beginning(&self, bytes: usize) -> Option<Words> {
        self.0.get(..bytes).map(|beginning| Words(beginning.to_owned()))
    }
}

impl fmt::Debug for Words {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Words({} bytes)", self.0.len())
    }
}

// A value with such texts in it: a model's message, or what it asks an ability for.
#[derive(Clone, PartialEq)]
pub struct WordedJson(Json);

impl WordedJson {
    pub fn new(value: Json) -> WordedJson {
        WordedJson(value)
    }

    pub fn json(&self) -> &Json {
        &self.0
    }

    pub fn into_json(self) -> Json {
        self.0
    }
}

impl fmt::Debug for WordedJson {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "WordedJson({})", self.0.kind())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_prints_a_text_learns_its_length_and_no_word() {
        let words = Words::new("John Doe is tired".to_owned());
        let message = WordedJson::new(Json::parse(br#"{"text":"John Doe"}"#).unwrap());

        let printed = format!("{words:?} {message:?}");
        assert_eq!(printed, "Words(17 bytes) WordedJson(an object)");
    }

    #[test]
    fn a_beginning_never_ends_inside_a_character() {
        let words = Words::new("é!".to_owned());

        let beginnings = [0, 1, 2, 3, 4].map(|bytes| words.beginning(bytes));
        let expected = [Some(""), None, Some("é"), Some("é!"), None];
        assert_eq!(
            beginnings,
            expected.map(|text| text.map(|text| Words::new(text.to_owned())))
        );
    }
}
