use std::cmp::Ordering;
use std::ops::RangeInclusive;

use crate::ids::NoteId;
use crate::time::EpochMillis;
use crate::values::{EnteredText, Name, Words};

// Something the lifter wants Coach to remember.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    id: NoteId,
    title: Name,
    body: Words,
    order: String,
    updated_at: Option<EpochMillis>,
}

impl Note {
    pub const MOST: usize = 10;
    pub const TITLE_CHARS: RangeInclusive<usize> = 1..=60;
    pub const BODY_BYTES: RangeInclusive<usize> = 0..=500;

    pub fn new(id: NoteId, title: Name, body: String, order: String) -> Note {
        Note {
            id,
            title,
            body: Words::new(body),
            order,
            updated_at: None,
        }
    }

    // The page's order: a note from before keys were kept has none, and stands before every one that does.
    pub fn compare_place(&self, other: &Note) -> Ordering {
        self.order.cmp(&other.order).then_with(|| self.id.cmp(&other.id))
    }

    pub fn id(&self) -> &NoteId {
        &self.id
    }

    pub fn title(&self) -> &Name {
        &self.title
    }

    pub fn body(&self) -> &str {
        self.body.as_str()
    }

    // Its order key among the notes, which a move alone changes.
    pub fn order(&self) -> &str {
        &self.order
    }

    pub fn updated_at(&self) -> Option<EpochMillis> {
        self.updated_at
    }

    // As its editor shows it. A title that was cut from the body's own first line is told once.
    pub fn text(&self) -> String {
        let body = self.body.as_str();
        let (first_line, _) = NoteText::first_line(body);
        let cut = NoteText::cut_title(first_line);
        if cut.is_some_and(|cut| Name::new(&cut).reads_as(&self.title)) {
            return body.to_owned();
        }

        match body.is_empty() {
            true => self.title.as_str().to_owned(),
            false => format!("{}\n{body}", self.title.as_str()),
        }
    }

    pub fn says_the_same_as(&self, other: &Note) -> bool {
        self.title == other.title && self.body == other.body
    }

    // As an edit leaves it: what the edit does not say stays, and so does its place.
    pub fn edited(&self, title: Option<&Name>, body: Option<&Words>) -> Note {
        Note {
            title: title.unwrap_or(&self.title).clone(),
            body: body.unwrap_or(&self.body).clone(),
            ..self.clone()
        }
    }

    pub fn with_updated_at(self, updated_at: EpochMillis) -> Note {
        Note {
            updated_at: Some(updated_at),
            ..self
        }
    }
}

// The one text a note is written as, taken apart into its title and its body. Every client cuts it alike, for a note goes to all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteText {
    title: EnteredText,
    body: EnteredText,
}

impl NoteText {
    // The most letters of a line that is cut, where no space falls among them.
    const CUT_CHARS: usize = 59;

    // A first line that a title holds is the title. A longer one stays in the body whole, under a title cut from it.
    pub fn new(typed: &str) -> NoteText {
        let entered = EnteredText::new(typed);
        let (first_line, rest) = NoteText::first_line(entered.as_str());

        match NoteText::cut_title(first_line) {
            Some(cut) => NoteText {
                title: EnteredText::new(&cut),
                body: entered,
            },
            None => NoteText {
                title: EnteredText::new(first_line),
                body: EnteredText::new(rest),
            },
        }
    }

    pub fn title(&self) -> &str {
        self.title.as_str()
    }

    pub fn body(&self) -> &str {
        self.body.as_str()
    }

    // The first line and what stands below it. A line that ends as Windows ends one goes on, as it does for the iPhone.
    fn first_line(text: &str) -> (&str, &str) {
        let ends = text.match_indices('\n').map(|(at, _)| at);
        let mut line_ends = ends.filter(|at| !text[..*at].ends_with('\r'));

        match line_ends.next() {
            Some(at) => (&text[..at], &text[at + 1..]),
            None => (text, ""),
        }
    }

    // None of a line that a title holds whole.
    fn cut_title(line: &str) -> Option<String> {
        let line: Vec<char> = line.trim_matches(NoteText::is_blank_of_a_line).chars().collect();
        let most = *Note::TITLE_CHARS.end();
        if line.len() <= most {
            return None;
        }

        let last_space = line[..most].iter().rposition(|letter| *letter == ' ');
        let cut: String = line[..last_space.unwrap_or(NoteText::CUT_CHARS)].iter().collect();
        Some(format!(
            "{}\u{2026}",
            cut.trim_end_matches(NoteText::is_blank_of_a_line)
        ))
    }

    // The blanks the iPhone measures a line without, which are not those every client trims a text by.
    fn is_blank_of_a_line(letter: char) -> bool {
        matches!(
            letter,
            '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
        )
    }
}
