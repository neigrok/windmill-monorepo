use crate::day::Day;
use crate::document::{Document, Source};
use crate::errors::{Breach, Field, Violation};

// A person's answer on one of a page's two scales, where zero is an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Answer(u8);

impl Answer {
    pub const MIN: i64 = 0;
    pub const MAX: i64 = 10;

    pub fn new(field: Field, written: i64) -> Result<Answer, Violation> {
        if written < Answer::MIN {
            return Err(Violation::new(field, Breach::Below { min: Answer::MIN }));
        }
        if written > Answer::MAX {
            return Err(Violation::new(field, Breach::Above { max: Answer::MAX }));
        }

        Ok(Answer(written as u8))
    }

    pub fn number(self) -> u8 {
        self.0
    }
}

// A page's fields as a store holds them, each absent where nothing was written.
#[derive(Default)]
pub struct WrittenPage {
    pub body: Option<String>,
    pub mood: Option<i64>,
    pub energy: Option<i64>,
    pub source: Option<String>,
}

// A day of the journal: its words, and the person's answers of that day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    day: Day,
    document: Document,
    mood: Option<Answer>,
    energy: Option<Answer>,
}

impl Page {
    pub const MAX_BODY_BYTES: usize = 131_072;

    // The fields are checked in the order the contract gives them, and the first refused one answers.
    pub fn new(day: Day, written: WrittenPage) -> Result<Page, Violation> {
        let body = written.body.unwrap_or_default();
        if body.contains('\0') {
            return Err(Violation::new(Field::Body, Breach::Nul));
        }
        Page::check_length(&body)?;

        let mood = written.mood.map(|mood| Answer::new(Field::Mood, mood)).transpose()?;
        let energy = written.energy.map(|energy| Answer::new(Field::Energy, energy)).transpose()?;

        let source = match written.source {
            None => Source::Typed,
            Some(name) => Source::all()
                .into_iter()
                .find(|source| source.name() == name)
                .ok_or(Violation::new(Field::Source, Breach::NotOneOf))?,
        };

        Ok(Page {
            day,
            document: Document::new(body, source),
            mood,
            energy,
        })
    }

    fn check_length(body: &str) -> Result<(), Violation> {
        if body.len() > Page::MAX_BODY_BYTES {
            let breach = Breach::TooLong {
                max: Page::MAX_BODY_BYTES,
                measured: body.len(),
            };
            return Err(Violation::new(Field::Body, breach));
        }

        Ok(())
    }

    // Whether it may be saved. Two texts joined in one page can be longer than that together.
    pub fn check(&self) -> Result<(), Violation> {
        Page::check_length(self.document.body())
    }

    // The same page with other words in it.
    pub fn with_body(&self, body: String) -> Result<Page, Violation> {
        let written = WrittenPage {
            body: Some(body),
            mood: self.mood.map(|mood| i64::from(mood.number())),
            energy: self.energy.map(|energy| i64::from(energy.number())),
            source: Some(self.document.source().name().to_owned()),
        };

        Page::new(self.day, written)
    }

    // The same page with words in it that were saved already, by a person here and by one elsewhere. They are shown whatever their length, so that whoever wrote them can shorten the page.
    pub fn with_joined_body(&self, body: String) -> Page {
        Page {
            document: Document::new(body, self.document.source()),
            ..self.clone()
        }
    }

    pub fn with_mood(self, mood: Option<Answer>) -> Page {
        Page { mood, ..self }
    }

    pub fn with_energy(self, energy: Option<Answer>) -> Page {
        Page { energy, ..self }
    }

    pub fn with_source(self, source: Source) -> Page {
        Page {
            document: Document::new(self.document.body().to_owned(), source),
            ..self
        }
    }

    // The page of a day on which nothing was written.
    pub fn empty(day: Day) -> Page {
        Page {
            day,
            document: Document::new(String::new(), Source::Typed),
            mood: None,
            energy: None,
        }
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn mood(&self) -> Option<Answer> {
        self.mood
    }

    pub fn energy(&self) -> Option<Answer> {
        self.energy
    }
}
