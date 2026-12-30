use device_kit::draft::RecordWrite;
use product_journal::first_run::FirstRun;
use product_journal::page::{Answer, Page};
use sync_core::json::Json;
use sync_core::number::Number;
use sync_core::text::diff3::Diff3;

use crate::drawn::JournalScope;

// What a save changes: a page beside the one it was typed over.
#[derive(Clone, Debug)]
pub struct PageEdit {
    typed: Page,
    typed_over: Page,
    changes_words: bool,
}

impl PageEdit {
    // A page left without writing where there was some is deleted, its answers with it. Whitespace over a page without writing is no words.
    pub fn new(typed: Page, typed_over: Page) -> PageEdit {
        let is_written = typed.document().has_writing();
        let was_written = typed_over.document().has_writing();
        if was_written && !is_written {
            return PageEdit {
                typed: Page::empty(typed.day()),
                typed_over,
                changes_words: true,
            };
        }

        let is_another_body = typed.document().body() != typed_over.document().body();
        PageEdit {
            typed,
            typed_over,
            changes_words: is_another_body && is_written,
        }
    }

    // Words spoken over a page. Where none of them stay, the page keeps its answers: nobody deleted it.
    pub fn spoken(typed: Page, typed_over: Page) -> PageEdit {
        let is_another_body = typed.document().body() != typed_over.document().body();
        let has_words = typed.document().has_writing() || typed_over.document().has_writing();

        PageEdit {
            typed,
            typed_over,
            changes_words: is_another_body && has_words,
        }
    }

    // The page as it stands, written over nothing.
    pub fn whole(page: Page) -> PageEdit {
        PageEdit {
            typed_over: Page::empty(page.day()),
            typed: page,
            changes_words: true,
        }
    }

    pub fn typed(&self) -> &Page {
        &self.typed
    }

    // Only the fields that changed. The source is the words' own, so it goes with them alone.
    pub fn record_write(&self) -> RecordWrite {
        let mut write = RecordWrite::new(JournalScope::PAGE, &self.typed.day().text());

        if self.changes_mood() {
            write = write.with_value("mood", PageEdit::answer_json(self.typed.mood()));
        }
        if self.changes_energy() {
            write = write.with_value("energy", PageEdit::answer_json(self.typed.energy()));
        }
        if self.changes_source() {
            let source = self.typed.document().source().name();
            write = write.with_value("source", Json::String(source.into()));
        }
        if self.changes_body() {
            let typed_over = self.typed_over.document().body();
            write = write.with_text("body", self.typed.document().body(), typed_over);
        }

        write
    }

    // How far the first run has come by this edit alone.
    pub fn first_run(&self) -> FirstRun {
        let mut first_run = FirstRun::default();

        if self.changes_words && self.typed.document().has_writing() {
            first_run = first_run.with_words();
        }
        let gives_mood = self.changes_mood() && self.typed.mood().is_some();
        let gives_energy = self.changes_energy() && self.typed.energy().is_some();
        if gives_mood || gives_energy {
            first_run = first_run.with_answer();
        }

        first_run
    }

    // A page with this edit in it, whatever has come to it since: its words join by the one text merge, and what else the edit changed takes the edit's value.
    pub fn joined_to(&self, page: &Page) -> Page {
        let mut joined = page.with_joined_body(self.joined_body(page.document().body()));

        if self.changes_mood() {
            joined = joined.with_mood(self.typed.mood());
        }
        if self.changes_energy() {
            joined = joined.with_energy(self.typed.energy());
        }
        if self.changes_source() {
            joined = joined.with_source(self.typed.document().source());
        }

        joined
    }

    fn joined_body(&self, body: &str) -> String {
        if !self.changes_words {
            return body.to_owned();
        }

        let typed_over = self.typed_over.document().body();
        let joined = Diff3::new(typed_over, body, self.typed.document().body());
        joined.text().to_owned()
    }

    fn changes_body(&self) -> bool {
        self.changes_words && self.typed.document().body() != self.typed_over.document().body()
    }

    fn changes_source(&self) -> bool {
        self.changes_words && self.typed.document().source() != self.typed_over.document().source()
    }

    fn changes_mood(&self) -> bool {
        self.typed.mood() != self.typed_over.mood()
    }

    fn changes_energy(&self) -> bool {
        self.typed.energy() != self.typed_over.energy()
    }

    fn answer_json(answer: Option<Answer>) -> Json {
        match answer {
            Some(answer) => Json::Number(Number::count(u64::from(answer.number()))),
            None => Json::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use product_journal::day::Day;

    use product_journal::page::WrittenPage;

    use super::*;

    fn page(body: &str, mood: Option<i64>, energy: Option<i64>, source: &str) -> Page {
        let written = WrittenPage {
            body: Some(body.to_owned()),
            mood,
            energy,
            source: Some(source.to_owned()),
        };
        Page::new(Day::new("2026-10-04").unwrap(), written).unwrap()
    }

    #[test]
    fn an_edit_leaves_a_page_every_field_it_did_not_change() {
        let since = page("Small task", Some(3), Some(5), "spoken");

        let words = PageEdit::new(
            page("Big task", None, None, "typed"),
            page("Big", None, None, "typed"),
        );
        let joined = words.joined_to(&since);
        assert_eq!(joined.mood(), since.mood());
        assert_eq!(joined.energy(), since.energy());
        assert_eq!(joined.document().source(), since.document().source());

        let answers = PageEdit::new(
            page("Big", Some(10), Some(0), "typed"),
            page("Big", None, None, "typed"),
        );
        assert_eq!(
            answers.joined_to(&since),
            page("Small task", Some(10), Some(0), "spoken")
        );
    }
}
