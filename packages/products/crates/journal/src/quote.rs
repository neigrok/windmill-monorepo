use std::fmt;
use std::ops::Range;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::canonical_combining_class;

use crate::document::Document;

// Words taken from a page, and which of the places where the page says them is meant.
#[derive(Clone, PartialEq, Eq)]
pub struct Quote {
    words: String,
    occurrence: usize,
}

impl Quote {
    // Places count from 0. Where none is named, or one below that, the first is meant.
    pub fn new(words: String, occurrence: Option<i64>) -> Quote {
        let named = occurrence.and_then(|place| usize::try_from(place).ok());

        Quote {
            words,
            occurrence: named.unwrap_or(0),
        }
    }

    pub fn words(&self) -> &str {
        &self.words
    }

    // The bytes of the page that say it, however the page composes its letters, or none where it says the words no longer. A page that says them less often than was meant has the first place.
    pub fn find_in(&self, page: &Document) -> Option<Range<usize>> {
        let body = page.body();
        let spelling: Vec<char> = self.words.nfd().collect();
        let first = spelling.first().copied()?;

        let mut places: Vec<Range<usize>> = Vec::new();
        for (from, sign) in body.char_indices() {
            let is_passed = places.last().is_some_and(|place| from < place.end);
            if is_passed || sign.nfd().next() != Some(first) {
                continue;
            }

            // An accent belongs to the letter before it.
            let is_letter = from == 0 || canonical_combining_class(sign) == 0;
            let end = Quote::end_of_spelling(&spelling, &body[from..]).filter(|_| is_letter);
            places.extend(end.map(|end| from..from + end));
        }

        places.get(self.occurrence).or(places.first()).cloned()
    }

    // Where it ends in a text that begins with it, which is after a whole letter: without its accent a letter is another one.
    fn end_of_spelling(spelling: &[char], text: &str) -> Option<usize> {
        let mut spelled = spelling.iter();
        let mut rest = text;

        while !spelled.as_slice().is_empty() {
            let mut signs = rest.char_indices().skip(1);
            let next = signs.find(|(_, sign)| canonical_combining_class(*sign) == 0);
            let (letter, after) = rest.split_at(next.map_or(rest.len(), |(at, _)| at));

            if letter.is_empty() || !letter.nfd().all(|sign| spelled.next() == Some(&sign)) {
                return None;
            }
            rest = after;
        }

        Some(text.len() - rest.len())
    }
}

// A person's words reach no log.
impl fmt::Debug for Quote {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Quote")
            .field("words_bytes", &self.words.len())
            .field("occurrence", &self.occurrence)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Source;

    #[test]
    fn words_end_with_a_whole_letter_and_a_letter_is_one_however_it_is_composed() {
        let place = |words: &str, body: &str| {
            let page = Document::new(body.to_owned(), Source::Typed);
            Quote::new(words.to_owned(), None).find_in(&page)
        };

        assert_eq!(place("cafe", "cafe\u{301}, cafe"), Some(8..12));
        assert_eq!(place("cafe", "caf\u{e9}"), None);
        assert_eq!(place("\u{301}, tea", "cafe\u{301}, tea"), None);
        assert_eq!(place("\u{ac00}", "\u{ac01}"), None);

        let composed = "\u{9ad}\u{9be}\u{9b2}\u{9cb}";
        let decomposed = "\u{9ad}\u{9be}\u{9b2}\u{9c7}\u{9be}";
        assert_eq!(place(composed, decomposed), Some(0..15));
        assert_eq!(place(decomposed, composed), Some(0..12));
    }

    #[test]
    fn one_place_may_begin_where_the_one_before_it_ends() {
        let page = Document::new("BigBig task".to_owned(), Source::Typed);
        let places = [0, 1].map(|at| Quote::new("Big".to_owned(), Some(at)).find_in(&page));

        assert_eq!(places, [Some(0..3), Some(3..6)]);
    }

    #[test]
    fn a_quote_is_printed_without_a_word_of_it() {
        let quote = Quote::new("Big task".to_owned(), Some(2));

        assert_eq!(
            format!("{quote:?}"),
            "Quote { words_bytes: 8, occurrence: 2 }"
        );
    }
}
