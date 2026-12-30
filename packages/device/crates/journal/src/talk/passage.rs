use device_ai::words::Words;
use product_journal::document::Document;

use crate::talk::mark::TakeMark;

// A place in a text, counted in UTF-16 units as whoever draws it counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utf16Range {
    start: usize,
    end: usize,
}

impl Utf16Range {
    pub fn new(start: usize, end: usize) -> Utf16Range {
        Utf16Range { start, end }
    }

    pub fn start(self) -> usize {
        self.start
    }

    pub fn end(self) -> usize {
        self.end
    }

    fn units(text: &str) -> usize {
        text.encode_utf16().count()
    }
}

// The words of one turn, or all a call heard. Until they are settled they are shown and never saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpokenWords {
    words: Words,
    is_settled: bool,
}

impl SpokenWords {
    pub fn new(words: Words, is_settled: bool) -> SpokenWords {
        SpokenWords { words, is_settled }
    }
}

// The page a part of Talk shows, and what a screen marks on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownPage {
    text: Words,
    unsettled: Vec<Utf16Range>,
    passage: Option<Utf16Range>,
    saved: Words,
}

impl ShownPage {
    // A page whose every word is saved.
    pub fn new(text: Words, passage: Option<Utf16Range>) -> ShownPage {
        ShownPage {
            saved: text.clone(),
            text,
            unsettled: Vec::new(),
            passage,
        }
    }

    pub fn text(&self) -> &Words {
        &self.text
    }

    // Each turn that is shown and not saved.
    pub fn unsettled(&self) -> &[Utf16Range] {
        &self.unsettled
    }

    // The take's own words, or none where the page is not as the take left it.
    pub fn passage(&self) -> Option<Utf16Range> {
        self.passage
    }

    // The same page without a word that is not saved.
    pub fn saved(&self) -> &Words {
        &self.saved
    }
}

// What a take writes of a page: the words of each of its calls, in the order they were made, after the text that was there before it.
#[derive(Clone, Debug)]
pub struct Passage {
    before: Words,
    parts: Vec<Vec<SpokenWords>>,
}

impl Passage {
    const BLANK_LINE: &'static str = "\n\n";

    pub fn new(before: &str, parts: Vec<Vec<SpokenWords>>) -> Passage {
        Passage {
            before: Words::new(before.to_owned()),
            parts,
        }
    }

    // A saved page taken apart by its mark's lengths, or none where they do not give back the page byte for byte.
    pub fn read(page: &str, mark: &TakeMark) -> Option<Passage> {
        let (head, mut rest) = page.split_at_checked(mark.bytes_before())?;
        let mut parts = Vec::new();

        let has_words = mark.sessions().iter().any(|session| session.bytes_saved() > 0);
        if has_words && !head.is_empty() {
            rest = rest.strip_prefix(Passage::BLANK_LINE)?;
        }

        let mut is_after_words = false;
        for session in mark.sessions() {
            if session.bytes_saved() > 0 && is_after_words {
                rest = rest.strip_prefix(' ')?;
            }
            let (part, after) = rest.split_at_checked(session.bytes_saved())?;

            is_after_words = is_after_words || !part.is_empty();
            parts.push(vec![SpokenWords::new(Words::new(part.to_owned()), true)]);
            rest = after;
        }

        let is_all_read = match has_words {
            true => rest.is_empty(),
            false => !Document::is_writing(rest),
        };
        is_all_read.then(|| Passage::new(head, parts))
    }

    // The same passage with all that a call heard in the place of what was saved of it.
    pub fn with_part(mut self, place: usize, words: &Words) -> Passage {
        if let Some(part) = self.parts.get_mut(place) {
            *part = vec![SpokenWords::new(words.clone(), true)];
        }
        self
    }

    // The text the passage follows, which ends at its last character that is not whitespace.
    pub fn head(&self) -> &str {
        Document::without_trailing_whitespace(self.before.as_str())
    }

    // All on the page before the passage: the head and a blank line, or nothing on a page without writing.
    pub fn opening(&self) -> String {
        match self.head() {
            "" => String::new(),
            head => format!("{head}{}", Passage::BLANK_LINE),
        }
    }

    // What a save writes of each call. A turn without a word is left out, with the space that would join it.
    pub fn saved_parts(&self) -> Vec<Words> {
        let parts = self.parts.iter().map(|part| {
            let settled = part.iter().filter(|spoken| spoken.is_settled);
            let settled = settled.map(|spoken| spoken.words.as_str());
            let settled: Vec<&str> = settled.filter(|words| Document::is_writing(words)).collect();
            Words::new(settled.join(" "))
        });

        parts.collect()
    }

    // The page with all that is settled in it, or none while nothing is.
    pub fn page(&self) -> Option<String> {
        let parts = self.saved_parts();
        let parts: Vec<&str> =
            parts.iter().map(Words::as_str).filter(|part| !part.is_empty()).collect();

        (!parts.is_empty()).then(|| self.opening() + &parts.join(" "))
    }

    // The page with every word that was heard in it, or as it was before the take while none was.
    pub fn shown(&self) -> ShownPage {
        let spoken = self.parts.iter().flatten();
        let spoken = spoken.filter(|spoken| Document::is_writing(spoken.words.as_str()));

        let mut text = self.opening();
        let start = Utf16Range::units(&text);
        let mut end = start;
        let mut unsettled = Vec::new();

        for spoken in spoken {
            if end > start {
                text.push(' ');
                end += 1;
            }
            let from = end;
            text.push_str(spoken.words.as_str());
            end += Utf16Range::units(spoken.words.as_str());
            if !spoken.is_settled {
                unsettled.push(Utf16Range::new(from, end));
            }
        }

        if end == start {
            return ShownPage::new(self.before.clone(), None);
        }
        ShownPage {
            text: Words::new(text),
            unsettled,
            passage: Some(Utf16Range::new(start, end)),
            saved: self.page().map_or(self.before.clone(), Words::new),
        }
    }

    // Where the passage stands on a page that the take saved, or none on the page as it was before.
    pub fn range_in(&self, page: &str) -> Option<Utf16Range> {
        let opening = self.opening();
        let spoken = page.strip_prefix(&opening).filter(|spoken| Document::is_writing(spoken))?;

        let start = Utf16Range::units(&opening);
        Some(Utf16Range::new(start, start + Utf16Range::units(spoken)))
    }
}
