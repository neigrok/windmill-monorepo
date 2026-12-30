use std::fmt;

// How the words arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Typed,
    Spoken,
}

impl Source {
    pub fn all() -> [Source; 2] {
        [Source::Typed, Source::Spoken]
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::Typed => "typed",
            Source::Spoken => "spoken",
        }
    }
}

// A page's words, byte for byte as the engine keeps them, and how they arrived.
#[derive(Clone, PartialEq, Eq)]
pub struct Document {
    body: String,
    source: Source,
}

impl Document {
    // ECMAScript's whitespace, which the engine and every client judge a blank text by: the byte order mark is in it.
    const WHITESPACE: &[char] = &[
        '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}',
        '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}',
        '\u{2009}', '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
        '\u{feff}',
    ];

    pub fn new(body: String, source: Source) -> Document {
        Document { body, source }
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn has_writing(&self) -> bool {
        Document::is_writing(&self.body)
    }

    // Whether a text has a character that is not whitespace.
    pub fn is_writing(text: &str) -> bool {
        !text.trim_matches(Document::WHITESPACE).is_empty()
    }

    pub fn without_trailing_whitespace(text: &str) -> &str {
        text.trim_end_matches(Document::WHITESPACE)
    }
}

// A person's words reach no log, so no type that holds them prints them.
impl fmt::Debug for Document {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Document")
            .field("body_bytes", &self.body.len())
            .field("source", &self.source)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_holds_writing_where_one_character_is_not_whitespace_as_the_clients_count_it() {
        let has_writing = |body: &str| Document::new(body.to_owned(), Source::Typed).has_writing();

        let blanks = "\u{9}\u{a}\u{b}\u{c}\u{d}\u{20}\u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\
                      \u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\u{202f}\
                      \u{205f}\u{3000}\u{feff}";
        assert!(!has_writing(""));
        assert!(!has_writing(blanks));

        for body in ["\u{85}", "\u{200b}", "\u{180e}"] {
            assert!(has_writing(body));
        }
        assert!(has_writing(&format!("{blanks}x{blanks}")));
    }

    #[test]
    fn a_page_is_printed_without_a_word_of_it() {
        let page = Document::new("Big task".to_owned(), Source::Spoken);

        assert_eq!(
            format!("{page:?}"),
            "Document { body_bytes: 8, source: Spoken }"
        );
    }
}
