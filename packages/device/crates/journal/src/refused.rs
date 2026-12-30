use std::fmt;

use device_kit::refusals::{Refusal, Refusals};
use product_journal::day::Day;
use product_journal::page::Page;
use sync_core::delta::TextBase;
use sync_core::text::diff3::Diff3;
use sync_replica::model::notice::ReadNotice;

use crate::drawn::JournalScope;

// The words of one refused write, and those they were typed over.
#[derive(Clone)]
struct RefusedWords {
    typed: String,
    typed_over: String,
}

// A save of a page that the account did not take. No record holds its words, so the page is shown with them in it, and its next save carries them on.
#[derive(Clone)]
pub struct RefusedSave {
    read: ReadNotice,
    day: Day,
    writes: Vec<RefusedWords>,
}

// A person's words reach no log, so no type that holds them prints them.
impl fmt::Debug for RefusedSave {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RefusedSave")
            .field("read", &self.read)
            .field("day", &self.day)
            .finish_non_exhaustive()
    }
}

impl RefusedSave {
    // The saves among what was refused, in the order they were made.
    pub fn all(refusals: &Refusals) -> Vec<RefusedSave> {
        refusals.all().iter().filter_map(RefusedSave::new).collect()
    }

    // None of a refusal that holds no page.
    fn new(refusal: &Refusal) -> Option<RefusedSave> {
        let pages = refusal.records().iter().filter_map(|record| {
            let name = record.written().name();
            let id = name.id().text().filter(|_| name.type_name() == JournalScope::PAGE)?;
            Some((Day::new(&id).ok()?, record.written()))
        });
        let pages: Vec<_> = pages.collect();
        let (day, _) = *pages.first()?;

        let texts = pages.iter().filter(|(of_day, _)| *of_day == day);
        let texts = texts.flat_map(|(_, written)| written.texts());
        let writes = texts.map(|(_, write)| RefusedWords {
            typed: write.text().to_owned(),
            typed_over: match write.base() {
                TextBase::Text(text) => text.to_string(),
                // The queue keeps every text that was typed over, so none is ever missing here.
                TextBase::Rev(_) => String::new(),
            },
        });

        Some(RefusedSave {
            read: refusal.as_read().clone(),
            day,
            writes: writes.collect(),
        })
    }

    pub fn as_read(&self) -> &ReadNotice {
        &self.read
    }

    pub fn day(&self) -> Day {
        self.day
    }

    // A page with these words in it, once, whichever of them it holds already.
    pub fn joined_to(&self, page: &Page) -> Page {
        let body = page.document().body().to_owned();
        let joined = self.writes.iter().fold(body, |body, write| {
            Diff3::new(&write.typed_over, &body, &write.typed).text().to_owned()
        });

        page.with_joined_body(joined)
    }

    // A page without these words, whichever of them it holds: as the account has it, which never took them.
    pub fn removed_from(&self, page: &Page) -> Page {
        let body = page.document().body().to_owned();
        let removed = self.writes.iter().fold(body, |body, write| {
            Diff3::new(&write.typed, &body, &write.typed_over).text().to_owned()
        });

        page.with_joined_body(removed)
    }
}
