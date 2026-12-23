use std::fmt;
use std::iter;

use crate::errors::{BodyTooLong, ValueError};

// The words a write brings to a page, kept byte for byte.
#[derive(Clone, PartialEq, Eq)]
pub struct Body(String);

impl Body {
    pub const MAX_BYTES: usize = 131_072;

    pub fn new(text: String) -> Result<Body, BodyTooLong> {
        if text.len() > Body::MAX_BYTES {
            return Err(BodyTooLong::new(text.len()));
        }

        Ok(Body(text))
    }

    pub fn into_text(self) -> String {
        self.0
    }
}

// A person's words and ratings reach no log, so no type that holds them prints them.
impl fmt::Debug for Body {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Body({} bytes)", self.0.len())
    }
}

// An answer on either scale, where zero is one: a scale left unanswered holds no rating.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rating(u8);

impl Rating {
    pub const MAX: u8 = 10;

    pub fn new(value: i64) -> Result<Rating, ValueError> {
        match u8::try_from(value) {
            Ok(rating) if rating <= Rating::MAX => Ok(Rating(rating)),
            Ok(_) | Err(_) => Err(ValueError::Rating),
        }
    }

    pub fn value(self) -> u8 {
        self.0
    }
}

impl fmt::Debug for Rating {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Rating(redacted)")
    }
}

// How the words arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Typed,
    Spoken,
}

// A document as a page holds it, not judged: one from before the bounds may be longer, or rated without a word.
#[derive(Clone, PartialEq, Eq)]
pub struct HeldDocument {
    body: String,
    mood: Option<Rating>,
    energy: Option<Rating>,
    source: Source,
}

impl HeldDocument {
    // ECMAScript's whitespace, which every client trims by: the byte order mark is in it and U+0085 is not.
    const WHITESPACE: &[char] = &[
        '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}',
        '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}',
        '\u{2009}', '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
        '\u{feff}',
    ];

    pub fn new(
        body: String,
        mood: Option<Rating>,
        energy: Option<Rating>,
        source: Source,
    ) -> HeldDocument {
        HeldDocument {
            body,
            mood,
            energy,
            source,
        }
    }

    pub fn empty() -> HeldDocument {
        HeldDocument::new(String::new(), None, None, Source::Typed)
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn mood(&self) -> Option<Rating> {
        self.mood
    }

    pub fn energy(&self) -> Option<Rating> {
        self.energy
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn has_writing(&self) -> bool {
        !self.writing().is_empty()
    }

    // Whether the other's writing already stands here in whole words: each end at whitespace or at an edge of this body.
    fn holds(&self, other: &HeldDocument) -> bool {
        let writing = other.writing();
        let after_whitespace = self
            .body
            .match_indices(HeldDocument::WHITESPACE)
            .map(|(at, whitespace)| at + whitespace.len());

        iter::once(0).chain(after_whitespace).any(|start| {
            self.body[start..]
                .strip_prefix(writing)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(HeldDocument::WHITESPACE))
        })
    }

    fn writing(&self) -> &str {
        self.body.trim_matches(HeldDocument::WHITESPACE)
    }
}

impl fmt::Debug for HeldDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HeldDocument")
            .field("body_bytes", &self.body.len())
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

// A document a write may leave on a page: a body within its bound, and nothing at all where it holds no writing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document(HeldDocument);

impl Document {
    pub fn new(
        body: Body,
        mood: Option<Rating>,
        energy: Option<Rating>,
        source: Source,
    ) -> Document {
        let document = HeldDocument::new(body.into_text(), mood, energy, source);
        if !document.has_writing() {
            return Document(HeldDocument::empty());
        }

        Document(document)
    }

    // A day written in two places as one document: the held words, then the added, and an added rating over a held one.
    pub fn joined(held: &HeldDocument, added: &Document) -> Result<Document, BodyTooLong> {
        let added = &added.0;

        let text = match (held.has_writing(), added.has_writing()) {
            (false, _) => added.body().to_owned(),
            (true, false) => held.body().to_owned(),
            (true, true) if added.holds(held) => added.body().to_owned(),
            (true, true) => {
                let held_words = held.body().trim_end_matches(HeldDocument::WHITESPACE);
                let added_words = added.body().trim_start_matches(HeldDocument::WHITESPACE);
                format!("{held_words}\n\n{added_words}")
            }
        };
        let body = Body::new(text)?;

        let mood = added.mood().or(held.mood());
        let energy = added.energy().or(held.energy());
        let source = match held.source() {
            Source::Spoken if held.has_writing() => Source::Spoken,
            Source::Spoken | Source::Typed => added.source(),
        };

        Ok(Document::new(body, mood, energy, source))
    }

    pub fn into_held(self) -> HeldDocument {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_bounded_in_bytes_and_kept_byte_for_byte() {
        let longest = "é".repeat(65_536);
        let body = Body::new(longest.clone()).unwrap();
        assert_eq!(body.into_text(), longest);

        let padded = " \tCafe\u{301}\r\n";
        let document = Document::new(
            Body::new(padded.to_owned()).unwrap(),
            None,
            None,
            Source::Typed,
        );
        assert_eq!(document.into_held().body(), padded);

        assert_eq!(
            Body::new(longest + "x").unwrap_err().to_string(),
            "a page's body is up to 131072 bytes, and this one is 131073"
        );
    }

    #[test]
    fn a_refused_rating_is_not_repeated() {
        assert_eq!(Rating::new(0).unwrap().value(), 0);
        assert_eq!(Rating::new(10).unwrap().value(), 10);

        for value in [-1, 11, 256] {
            assert_eq!(
                Rating::new(value).unwrap_err().to_string(),
                "a rating is a whole number from 0 to 10, and this one is not"
            );
        }
    }

    #[test]
    fn a_body_with_no_writing_makes_the_empty_document() {
        let blanks = "\u{9}\u{a}\u{b}\u{c}\u{d}\u{20}\u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\
                      \u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\u{202f}\
                      \u{205f}\u{3000}\u{feff}";
        let rating = Rating::new(5).unwrap();

        for text in ["", blanks] {
            let document = Document::new(
                Body::new(text.to_owned()).unwrap(),
                Some(rating),
                Some(rating),
                Source::Spoken,
            );
            assert_eq!(document.into_held(), HeldDocument::empty());
        }

        for text in ["\u{85}", "\u{200b}", "\u{180e}"] {
            let document = Document::new(
                Body::new(text.to_owned()).unwrap(),
                Some(rating),
                None,
                Source::Spoken,
            );
            assert_eq!(
                document.into_held(),
                HeldDocument::new(text.to_owned(), Some(rating), None, Source::Spoken)
            );
        }
    }

    #[test]
    fn two_documents_join_the_held_words_first_and_trimmed_only_where_they_meet() {
        let held = HeldDocument::new(
            " Held words.\u{feff}\n".to_owned(),
            Some(Rating::new(6).unwrap()),
            Some(Rating::new(3).unwrap()),
            Source::Spoken,
        );
        let added = Document::new(
            Body::new("\u{a0}\tAdded words. ".to_owned()).unwrap(),
            Some(Rating::new(1).unwrap()),
            None,
            Source::Typed,
        );

        let joined = Document::joined(&held, &added).unwrap();

        assert_eq!(
            joined.into_held(),
            HeldDocument::new(
                " Held words.\n\nAdded words. ".to_owned(),
                Some(Rating::new(1).unwrap()),
                Some(Rating::new(3).unwrap()),
                Source::Spoken,
            )
        );
    }

    #[test]
    fn a_text_that_holds_the_whole_of_the_other_s_writing_is_not_joined_to_it() {
        let held = HeldDocument::new("\n Held words. ".to_owned(), None, None, Source::Typed);
        let longer = Document::new(
            Body::new("Before. Held words.\nAfter.".to_owned()).unwrap(),
            None,
            None,
            Source::Typed,
        );
        let shorter = Document::new(
            Body::new("Held".to_owned()).unwrap(),
            None,
            None,
            Source::Typed,
        );

        let joined_longer = Document::joined(&held, &longer).unwrap();
        let joined_shorter = Document::joined(&held, &shorter).unwrap();

        assert_eq!(
            joined_longer.into_held().body(),
            "Before. Held words.\nAfter."
        );
        assert_eq!(joined_shorter.into_held().body(), "\n Held words.\n\nHeld");
    }

    #[test]
    fn a_text_is_held_in_whole_words_alone_wherever_they_stand() {
        let document = |body: &str| HeldDocument::new(body.to_owned(), None, None, Source::Typed);

        let word = document(" no\n");
        let bodies = [
            "no",
            "no more",
            "oh no",
            "oh no\nwell",
            "know no",
            "日\u{3000}no\u{feff}日",
            "I know",
            "nobody",
            "no, thanks",
            "éno",
            "noé",
            "\u{85}no",
            "no\u{85}",
        ];
        let holding_bodies: Vec<&str> =
            bodies.into_iter().filter(|body| document(body).holds(&word)).collect();
        assert_eq!(
            holding_bodies,
            [
                "no",
                "no more",
                "oh no",
                "oh no\nwell",
                "know no",
                "日\u{3000}no\u{feff}日"
            ]
        );

        let phrase = document("no and no");
        assert!(document("casino and no and no").holds(&phrase));
        assert!(!document("no  and no").holds(&phrase));
    }

    #[test]
    fn a_rating_of_zero_replaces_a_held_one_and_no_answer_keeps_it() {
        let zero = Rating::new(0).unwrap();
        let mood = Rating::new(6).unwrap();
        let energy = Rating::new(3).unwrap();
        let held = HeldDocument::new("Words.".to_owned(), Some(mood), Some(energy), Source::Typed);

        let answers = [(Some(zero), None), (None, Some(zero))];
        let joined_ratings = answers.map(|(added_mood, added_energy)| {
            let body = Body::new("More words.".to_owned()).unwrap();
            let added = Document::new(body, added_mood, added_energy, Source::Typed);

            let joined = Document::joined(&held, &added).unwrap().into_held();
            (joined.mood(), joined.energy())
        });

        assert_eq!(
            joined_ratings,
            [(Some(zero), Some(energy)), (Some(mood), Some(zero))]
        );
    }

    #[test]
    fn a_document_with_no_writing_lends_its_ratings_and_never_its_source() {
        let rating = Rating::new(6).unwrap();
        let blank = HeldDocument::new(" \u{a0}".to_owned(), Some(rating), None, Source::Spoken);
        let written = HeldDocument::new("Words. ".to_owned(), Some(rating), None, Source::Spoken);
        let added = Document::new(
            Body::new(" Added words.".to_owned()).unwrap(),
            None,
            None,
            Source::Typed,
        );
        let empty = Document::new(
            Body::new(" ".to_owned()).unwrap(),
            Some(Rating::new(1).unwrap()),
            None,
            Source::Spoken,
        );

        let onto_blank = Document::joined(&blank, &added).unwrap();
        let empty_onto_written = Document::joined(&written, &empty).unwrap();
        let empty_onto_blank = Document::joined(&blank, &empty).unwrap();

        assert_eq!(
            onto_blank.into_held(),
            HeldDocument::new(
                " Added words.".to_owned(),
                Some(rating),
                None,
                Source::Typed
            )
        );
        assert_eq!(empty_onto_written.into_held(), written);
        assert_eq!(empty_onto_blank.into_held(), HeldDocument::empty());
    }
}
